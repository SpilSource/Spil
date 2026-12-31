//! A single configuration writer shared by the watcher and authenticated editor.
pub(crate) mod mcp;
mod templates;
mod watch;

use crate::{AppState, security::HttpResult};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use spil_config::{ConfigApply, ConfigDraft, ConfigPlan, Error, Workspace};
use spil_model::{config::Config, id::ButtonId};
use spil_protocol::{ActionDecl, SideEffect, StateKeyDecl, StateType};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
};
use ts_rs::TS;

const INTERNAL: StatusCode = StatusCode::INTERNAL_SERVER_ERROR;

#[derive(Debug)]
pub(crate) struct Editor {
    proposals: mcp::Proposals,
    pub(crate) grants: crate::session::Grants,
    pub(crate) connectors: Arc<crate::connectors::Registry>,
    pub(crate) scheduler: crate::layout::Scheduler,
    data: Mutex<Data>,
    pub(crate) active: tokio::sync::watch::Sender<Arc<Revision>>,
}

#[derive(Debug)]
struct Data {
    ws: Workspace,
    error: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Revision {
    pub(crate) id: String,
    pub(crate) config: Config,
}

#[derive(Serialize, TS)]
struct ConfigView {
    revision: String,
    config: Config,
    error: Option<String>,
    undo: bool,
    actions: BTreeMap<String, Vec<ActionDecl>>,
    keys: Vec<StateKeyDecl>,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
struct ConfigUndo {
    base: String,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
struct ConfigTest {
    base: String,
    id: ButtonId,
}

pub(crate) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    templates::export(cfg)?;
    mcp::export(cfg)?;
    ConfigView::export_all(cfg)?;
    ConfigDraft::export_all(cfg)?;
    ConfigPlan::export_all(cfg)?;
    ConfigApply::export_all(cfg)?;
    ConfigUndo::export_all(cfg)?;
    ConfigTest::export_all(cfg)
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/config", get(view))
        .route("/api/config/plan", post(plan))
        .route("/api/config/apply", post(apply))
        .route("/api/config/undo", post(undo))
        .route("/api/config/test", post(test))
        .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        .merge(templates::routes())
}

impl AppState {
    pub fn with_config(mut self, root: &Path, private: &Path) -> Result<Self, Error> {
        let ws = Workspace::open(root, private)?;
        let editor = Arc::new(Editor {
            proposals: Default::default(),
            grants: Default::default(),
            connectors: crate::connectors::Registry::new(&self),
            scheduler: Default::default(),
            data: Mutex::new(Data { ws, error: None }),
            active: tokio::sync::watch::Sender::new(Arc::default()),
        });
        editor.reload();
        watch::start(root.canonicalize()?, Arc::downgrade(&editor));
        self.config = Some(editor);
        Ok(self)
    }
    pub(crate) fn editor(&self) -> HttpResult<&Arc<Editor>> {
        self.config.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)
    }
}

impl Editor {
    fn publish(&self, ws: &Workspace) -> Result<(), Error> {
        if self.active.borrow().id != ws.revision() {
            let config = ws.resolved()?;
            self.active.send_replace(Arc::new(Revision {
                id: ws.revision().into(),
                config,
            }));
            self.connectors
                .configure(&self.active.borrow().config, None);
        }
        Ok(())
    }
    fn reload(&self) {
        if let Ok(mut data) = self.data.lock() {
            let result = data.ws.refresh();
            // On a restart the working tree may already be invalid. The
            // checked-in revision is still available for the running deck.
            let published = self.publish(&data.ws);
            data.error = result.and(published).err().map(|e| e.to_string());
        }
    }
    async fn work<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&mut Data) -> Result<T, Error> + Send + 'static,
    ) -> HttpResult<T> {
        let editor = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut data = editor.data.lock().map_err(|_| INTERNAL)?;
            let old = data.ws.revision().to_owned();
            let result = f(&mut data).map_err(|e| match e {
                Error::Conflict | Error::Busy => StatusCode::CONFLICT,
                Error::Invalid(_) | Error::Files(_) | Error::Json(_) | Error::Assets(_) => {
                    StatusCode::UNPROCESSABLE_ENTITY
                }
                _ => INTERNAL,
            })?;
            if old != data.ws.revision() {
                editor.publish(&data.ws).map_err(|_| INTERNAL)?;
                data.error = None;
            }
            Ok(result)
        })
        .await
        .map_err(|_| INTERNAL)?
    }
}

async fn view(State(hub): State<AppState>, headers: HeaderMap) -> HttpResult<Json<ConfigView>> {
    hub.security()?.editor(&headers).await?;
    describe(&hub).await
}

async fn describe(hub: &AppState) -> HttpResult<Json<ConfigView>> {
    let mut view = hub
        .editor()?
        .work(|data| {
            Ok(ConfigView {
                revision: data.ws.revision().into(),
                config: data.ws.config().clone(),
                error: data.error.clone(),
                undo: data.ws.can_undo()?,
                keys: vec![],
                actions: BTreeMap::new(),
            })
        })
        .await?;
    let names: Vec<_> = hub.deck.initial().entries.into_keys().collect();
    let toggle = ActionDecl {
        id: "toggle".into(),
        title: "Toggle Studio control".into(),
        description: None,
        side_effect: SideEffect::Local,
        params_schema: json!({
            "type":"object",
            "properties":{"key":{"type":"string","enum":names}},
            "required":["key"],
            "additionalProperties":false
        }),
    };
    view.actions.insert("mock".into(), vec![toggle]);
    view.keys.extend(names.into_iter().map(|name| StateKeyDecl {
        key: format!("mock.{name}"),
        title: None,
        ty: StateType::Bool,
    }));
    if let Some(pc) = &hub.pc {
        for (group, catalog) in pc.catalogs(&view.config).await {
            if group == "obs" {
                continue;
            }
            for field in catalog
                .state
                .iter()
                .filter(|key| key.key.starts_with("obs."))
            {
                let mut key = field.clone();
                if group == "pc" {
                    view.keys.push(key.clone())
                }
                key.key = format!("{group}.{}", field.key);
                view.keys.push(key);
            }
            if group == "pc" {
                let obs: Vec<_> = catalog
                    .actions
                    .iter()
                    .filter_map(|action| {
                        let name = action.id.strip_prefix("obs.")?;
                        Some(ActionDecl {
                            id: name.into(),
                            ..action.clone()
                        })
                    })
                    .collect();
                if !obs.is_empty() {
                    view.actions.insert("obs".into(), obs);
                }
            }
            if !catalog.actions.is_empty() {
                view.actions.insert(group.clone(), catalog.actions);
            }
            // These are the fields projected by the hub, including while a PC is offline.
            for (name, ty) in [
                ("os", StateType::String),
                ("focused_app", StateType::String),
                ("machine", StateType::String),
                ("muted", StateType::Bool),
                (
                    "volume",
                    StateType::Number {
                        min: Some(0.),
                        max: Some(1.),
                        unit: None,
                    },
                ),
            ] {
                view.keys.push(StateKeyDecl {
                    key: format!("{group}.{name}"),
                    title: None,
                    ty,
                });
            }
        }
    }
    hub.editor()?
        .connectors
        .describe(&mut view.actions, &mut view.keys);
    Ok(Json(view))
}

// Changing a destination or its secret allowlist can transfer vault contents.
// The workspace rechecks the same base at commit time under its writer guard.
async fn authorize(
    hub: &AppState,
    headers: &HeaderMap,
    base: &str,
    config: &Config,
) -> HttpResult<String> {
    let security = hub.security()?;
    let actor = security.editor(headers).await?;
    let revision = hub.editor()?.active.borrow().clone();
    if revision.id != base {
        return Err(StatusCode::CONFLICT);
    }
    if config.templates != revision.config.templates
        || config.template_locks != revision.config.template_locks
    {
        return Err(StatusCode::FORBIDDEN);
    }
    if config.connectors != revision.config.connectors {
        if security.insecure {
            return Err(StatusCode::FORBIDDEN);
        }
        security.admin(headers).await?;
    }
    Ok(actor)
}

async fn plan(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ConfigDraft>,
) -> HttpResult<Json<ConfigPlan>> {
    authorize(&hub, &headers, &input.base, &input.config).await?;
    hub.editor()?
        .work(move |data| data.ws.plan(&input))
        .await
        .map(Json)
}

async fn apply(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ConfigApply>,
) -> HttpResult<Json<ConfigView>> {
    let actor = authorize(&hub, &headers, &input.base, &input.config).await?;
    let device = actor.clone();
    let revision = hub
        .editor()?
        .work(move |data| data.ws.apply(&input, &actor))
        .await?;
    hub.security()?
        .audit(&format!("config.apply:{revision}"), &device)
        .await?;
    describe(&hub).await
}

async fn undo(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ConfigUndo>,
) -> HttpResult<Json<ConfigView>> {
    let actor = hub.security()?.editor(&headers).await?;
    let base = input.base.clone();
    if hub
        .editor()?
        .work(move |data| data.ws.undo_changes_connectors(&base))
        .await?
    {
        if hub.security()?.insecure {
            return Err(StatusCode::FORBIDDEN);
        }
        hub.security()?.admin(&headers).await?;
    }
    let device = actor.clone();
    let revision = hub
        .editor()?
        .work(move |data| data.ws.undo(&input.base, &actor))
        .await?;
    hub.security()?
        .audit(&format!("config.undo:{revision}"), &device)
        .await?;
    describe(&hub).await
}

async fn test(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ConfigTest>,
) -> HttpResult<StatusCode> {
    let security = hub.security()?;
    let actor = security.editor(&headers).await?;
    let revision = hub.editor()?.active.borrow().clone();
    if input.base != revision.id {
        return Err(StatusCode::CONFLICT);
    }
    let button = revision
        .config
        .buttons
        .get(&input.id)
        .ok_or(StatusCode::NOT_FOUND)?;
    security
        .audit(&format!("config_test:{}", input.id), &actor)
        .await?;
    crate::layout::test(&hub, &revision, button).await?;
    Ok(StatusCode::NO_CONTENT)
}
