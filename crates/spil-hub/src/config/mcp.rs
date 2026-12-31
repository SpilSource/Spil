//! MCP is a separate HTTPS principal; it can queue edits, never commit them.
mod proposals;

use super::*;
use axum::{
    extract::Request,
    middleware::{self, Next},
    response::Response,
};
use proposals::Change;
pub(super) use proposals::Proposals;
use serde_json::Value;
use spil_mcp::{Principal, Tool};
use spil_protocol::{Scope, StatePath, StateValue};

pub(super) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    proposals::export(cfg)
}

pub(crate) fn routes(hub: AppState) -> Router {
    spil_mcp::router(Backend(hub.clone()))
        .route_layer(middleware::from_fn_with_state(hub.clone(), authenticate))
        .merge(proposals::routes().with_state(hub))
}

async fn authenticate(
    State(hub): State<AppState>,
    mut req: Request,
    next: Next,
) -> HttpResult<Response> {
    let security = hub.security()?;
    if security.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    security.limit("mcp.request", 600).await?;
    let device = security.mcp_device(req.headers()).await?;
    req.headers_mut().remove(axum::http::header::AUTHORIZATION);
    req.extensions_mut().insert(Principal {
        id: device.id,
        scopes: device.scopes,
    });
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, 1024 * 1024)
        .await
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    Ok(next.run(Request::from_parts(parts, bytes.into())).await)
}

#[derive(Clone)]
struct Backend(AppState);

impl spil_mcp::Backend for Backend {
    async fn call(&self, principal: Principal, tool: Tool) -> Result<Value, String> {
        self.dispatch(principal, tool)
            .await
            .map_err(|s| format!("Spil: {s}"))
    }
}

impl Backend {
    async fn dispatch(&self, principal: Principal, tool: Tool) -> HttpResult<Value> {
        let hub = &self.0;
        let security = hub.security()?;
        let scope = tool.scope();
        let id = &principal.id;
        let device = security.mcp_active(id).await?;
        if !device.scopes.contains(&scope) {
            return Err(StatusCode::FORBIDDEN);
        }
        let name = tool.name();
        let (key, limit) = match scope {
            Scope::McpRead => ("mcp.read", 240),
            Scope::McpExecute => ("mcp.execute", 60),
            Scope::McpEdit => ("mcp.edit", 12),
            _ => return Err(StatusCode::FORBIDDEN),
        };
        security.limit(key, limit).await?;
        security.audit(&format!("mcp.call:{name}"), id).await?;
        let result = run(hub, id, tool).await;
        let outcome = if result.is_ok() { "ok" } else { "failed" };
        security.audit(&format!("mcp.{outcome}:{name}"), id).await?;
        result
    }
}

fn page<T: Serialize>(
    query: &str,
    offset: usize,
    items: impl IntoIterator<Item = (String, T)>,
) -> HttpResult<Value> {
    if query.len() > 256 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let needle = query.trim().to_lowercase();
    let mut total = 0;
    let mut rows = Vec::new();
    for (key, row) in items {
        if key.to_lowercase().contains(&needle) {
            if total >= offset && rows.len() < 50 {
                rows.push(row)
            }
            total += 1;
        }
    }
    Ok(json!({"items":rows,"total":total,"offset":offset}))
}

async fn run(hub: &AppState, id: &str, tool: Tool) -> HttpResult<Value> {
    let editor = hub.editor()?;
    let revision = editor.active.borrow().clone();
    let config = &revision.config;
    match tool {
        Tool::GetSchema => Ok(json!({"base":revision.id,"schema":schemars::schema_for!(Config)})),
        Tool::ListStateKeys { query, offset } => {
            let mut keys = describe(hub).await?.0.keys;
            editor.connectors.extend_catalog(&mut keys);
            keys.sort_by(|a, b| a.key.cmp(&b.key));
            keys.dedup_by(|a, b| a.key == b.key);
            page(
                &query,
                offset,
                keys.into_iter().map(|k| {
                    (
                        format!("{} {}", k.key, k.title.as_deref().unwrap_or_default()),
                        k,
                    )
                }),
            )
        }
        Tool::GetState { key } => {
            let path = key
                .parse::<StatePath>()
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            let snapshot = crate::layout::snapshot(hub, config).await?;
            let state = snapshot
                .values
                .get(&path)
                .cloned()
                .or_else(|| editor.connectors.value(&path))
                .unwrap_or(StateValue::Unknown);
            Ok(json!({"key":key,"state":state}))
        }
        Tool::ListActions { query, offset } => {
            let view = describe(hub).await?.0;
            page(
                &query,
                offset,
                view.actions.into_iter().flat_map(|(id, actions)| {
                    actions.into_iter().map(move |action| {
                        (
                            format!("{id}.{} {}", action.id, action.title),
                            json!({"connector":id,"action":action}),
                        )
                    })
                }),
            )
        }
        Tool::ListButtons { query, offset } => page(
            &query,
            offset,
            config.buttons.values().map(|button| {
                let row = json!({"id":button.id,"label":button.label});
                (row.to_string(), row)
            }),
        ),
        Tool::ListProfiles { query, offset } => page(
            &query,
            offset,
            config.profiles.values().map(|p| {
                (
                    p.id.to_string(),
                    json!({"id":p.id,"home":p.home,"pages":p.pages,"dock":p.dock}),
                )
            }),
        ),
        Tool::Press { profile, button } => {
            let view = spil_model::profile::flatten(config, &profile)
                .map_err(|_| StatusCode::NOT_FOUND)?;
            let binding = view.buttons.get(&button).ok_or(StatusCode::NOT_FOUND)?;
            crate::layout::test(hub, &revision, binding).await?;
            Ok(json!({"status":"done"}))
        }
        Tool::RunAction { call } => {
            if let Some(connector) = config.connectors.get(&call.connector) {
                connector
                    .validate_call(&call)
                    .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
            }
            let snapshot = crate::layout::snapshot(hub, config).await?;
            if !Arc::ptr_eq(&revision, &editor.active.borrow()) {
                return Err(StatusCode::CONFLICT);
            }
            snapshot.invoke(hub, config, &call).await?;
            Ok(json!({"status":"done"}))
        }
        Tool::ProposeConfigChange { base, config } => {
            proposals::submit(
                hub,
                id,
                Change::Config(Box::new(ConfigDraft { base, config })),
            )
            .await
        }
        Tool::InstallTemplate { request } => {
            proposals::submit(hub, id, Change::Template(request)).await
        }
    }
}
