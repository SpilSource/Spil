use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use spil_model::id::{ConnectorId, SecretName};
use spil_protocol::{ActionDecl, SecretString, StateKeyDecl, StateType, StateValue};
use std::collections::BTreeMap;
use ts_rs::TS;

use super::{AppState, HttpResult, Link, Registry, storage_key};

#[derive(Serialize, TS)]
struct ConnectorStatus {
    id: String,
    online: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    last_event: Option<String>,
    actions: usize,
    keys: usize,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
struct ConnectorSecret {
    name: SecretName,
    value: SecretString,
}

#[derive(Deserialize)]
struct Search {
    id: ConnectorId,
    #[serde(default)]
    query: String,
    #[serde(default)]
    offset: usize,
}

#[derive(Serialize, TS)]
struct ConnectorPage {
    keys: Vec<StateKeyDecl>,
    total: usize,
}

pub(crate) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    ConnectorStatus::export_all(cfg)?;
    ConnectorSecret::export_all(cfg)?;
    ConnectorPage::export_all(cfg)
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/connector", get(super::socket::upgrade))
        .route("/api/connectors", get(status))
        .route("/api/connectors/catalog", get(catalog))
        .route("/api/connectors/secret", post(secret))
        .layer(DefaultBodyLimit::max(32 * 1024))
}

impl Link {
    fn entities(&self) -> Option<&super::Entries> {
        matches!(&self.spec, super::Connector::HomeAssistant { .. })
            .then(|| self.state.as_deref())
            .flatten()
    }
    fn keys(&self) -> impl Iterator<Item = StateKeyDecl> + '_ {
        self.caps
            .state
            .iter()
            .map(|field| {
                let mut field = field.clone();
                field.key = format!("{}.{}", self.spec.id(), field.key);
                field
            })
            .chain(self.entities().into_iter().flatten().map(|(key, value)| {
                let ty = match value {
                    StateValue::Known(v) if v.is_boolean() => StateType::Bool,
                    StateValue::Known(v) if v.is_number() => StateType::Number {
                        min: None,
                        max: None,
                        unit: None,
                    },
                    _ => StateType::String,
                };
                StateKeyDecl {
                    key: format!("{}.{key}", self.spec.id()),
                    title: None,
                    ty,
                }
            }))
    }
}

impl Registry {
    pub(crate) fn extend_catalog(&self, keys: &mut Vec<StateKeyDecl>) {
        for link in self.lock().values() {
            keys.extend(link.keys().skip(50))
        }
    }

    pub(crate) fn value(&self, path: &spil_protocol::StatePath) -> Option<StateValue> {
        let links = self.lock();
        let link = links.iter().find(|(id, _)| id.as_str() == path.source())?.1;
        link.state.as_ref()?.get(path.key()).cloned()
    }

    pub(crate) fn describe(
        &self,
        actions: &mut BTreeMap<String, Vec<ActionDecl>>,
        keys: &mut Vec<StateKeyDecl>,
    ) {
        for (id, link) in self.lock().iter() {
            actions.insert(id.to_string(), link.caps.actions.clone());
            // Catalog search handles the long tail without bloating each config response.
            keys.extend(link.keys().take(50));
        }
    }
}

async fn status(
    State(hub): State<AppState>,
    headers: HeaderMap,
) -> HttpResult<Json<Vec<ConnectorStatus>>> {
    hub.security()?.admin(&headers).await?;
    let editor = hub.editor()?;
    let active = editor.active.borrow();
    let links = editor.connectors.lock();
    Ok(Json(
        active
            .config
            .connectors
            .keys()
            .map(|id| {
                let link = links.get(id);
                ConnectorStatus {
                    id: id.to_string(),
                    online: link.is_some_and(|l| l.state.is_some()),
                    last_event: link.and_then(|l| l.last_event.borrow().clone()),
                    actions: link.map_or(0, |l| l.caps.actions.len()),
                    keys: link.map_or(0, |l| {
                        l.caps.state.len() + l.entities().map_or(0, BTreeMap::len)
                    }),
                }
            })
            .collect(),
    ))
}

async fn catalog(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<Search>,
) -> HttpResult<Json<ConnectorPage>> {
    hub.security()?.editor(&headers).await?;
    if query.query.len() > 256 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let links = hub.editor()?.connectors.lock();
    let link = links.get(&query.id).ok_or(StatusCode::NOT_FOUND)?;
    let needle = query.query.trim().to_lowercase();
    let mut page = ConnectorPage {
        keys: Vec::new(),
        total: 0,
    };
    for key in link.keys().filter(|k| {
        k.key.to_lowercase().contains(&needle)
            || k.title
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(&needle))
    }) {
        if page.total >= query.offset && page.keys.len() < 50 {
            page.keys.push(key)
        }
        page.total += 1;
    }
    Ok(Json(page))
}

async fn secret(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ConnectorSecret>,
) -> HttpResult<StatusCode> {
    let security = hub.security()?;
    let actor = security.admin(&headers).await?;
    if security.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    security.limit("connectors.secret", 30).await?;
    let value = input.value.expose();
    if value.trim().is_empty() || value.len() > 16384 || value.contains('\0') {
        return Err(super::INVALID);
    }
    let editor = hub.editor()?;
    let name = input.name.as_str();
    security
        .vault()
        .put(&storage_key(name), &input.value)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    editor
        .connectors
        .configure(&editor.active.borrow().config, Some(name));
    security
        .audit(&format!("connector.secret:{name}"), &actor)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
