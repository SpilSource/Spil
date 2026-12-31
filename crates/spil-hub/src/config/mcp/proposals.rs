use super::*;
use spil_templates::{TemplateApproval, TemplateEffect, TemplateRequest, TemplateReview};
use std::time::{Duration, Instant};

#[derive(Serialize, TS)]
struct McpProposal {
    id: String,
    device: String,
    name: String,
    tool: String,
    plan: ConfigPlan,
    effects: Vec<TemplateEffect>,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
struct McpDecision {
    id: String,
    token: String,
    accept: bool,
    approved: Vec<usize>,
}

pub(super) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    McpProposal::export_all(cfg)?;
    McpDecision::export_all(cfg)
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/mcp/proposals", get(list))
        .route("/api/mcp/decide", post(decide))
        .layer(DefaultBodyLimit::max(64 * 1024))
}

pub(super) enum Change {
    Config(Box<ConfigDraft>),
    Template(TemplateRequest),
}

struct Pending {
    created: Instant,
    change: Change,
    review: Arc<McpProposal>,
}

#[derive(Default)]
pub(in crate::config) struct Proposals(Mutex<BTreeMap<String, Pending>>);

impl std::fmt::Debug for Proposals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proposals").finish_non_exhaustive()
    }
}

impl Proposals {
    fn lock(&self) -> HttpResult<std::sync::MutexGuard<'_, BTreeMap<String, Pending>>> {
        let mut pending = self.0.lock().map_err(|_| INTERNAL)?;
        pending.retain(|_, p| p.created.elapsed() < Duration::from_secs(600));
        Ok(pending)
    }
}

pub(super) async fn submit(hub: &AppState, id: &str, change: Change) -> HttpResult<Value> {
    let editor = hub.editor()?;
    let device = hub.security()?.mcp_active(id).await?;
    let (review, tool) = match &change {
        Change::Config(input) => {
            let draft = input.clone();
            let review = editor
                .work(move |data| {
                    let current = data.ws.config();
                    if draft.config.templates != current.templates
                        || draft.config.template_locks != current.template_locks
                    {
                        return Err(Error::Invalid("use install_template".into()));
                    }
                    let plan = data.ws.plan(&draft)?;
                    if !plan.errors.is_empty() {
                        return Err(Error::Invalid("invalid proposal".into()));
                    }
                    let effects = spil_templates::config_effects(current, &draft.config);
                    Ok(TemplateReview { plan, effects })
                })
                .await?;
            (review, "propose_config_change")
        }
        Change::Template(request) => {
            // A remote tool cannot borrow the hub user's SSH credentials.
            if !(request.source.starts_with("https://") || request.source.starts_with("github:")) {
                return Err(StatusCode::FORBIDDEN);
            }
            let package = templates::download(hub, request).await?;
            let request = request.clone();
            let review = editor
                .work(move |data| Ok(package.plan(&data.ws, &request)))
                .await?
                .map_err(templates::status)?;
            (review, "install_template")
        }
    };
    if !review.plan.errors.is_empty() || review.plan.changes.is_empty() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let proposal = McpProposal {
        id: uuid::Uuid::new_v4().to_string(),
        device: device.id,
        name: device.name,
        tool: tool.into(),
        plan: review.plan,
        effects: review.effects,
    };
    if serde_json::to_vec(&proposal).map_err(|_| INTERNAL)?.len() > 1024 * 1024 {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    // Do not leak old values, parameters or a usable approval token to an
    // edit-only client. Full before/after and calls are for human review.
    let result = json!({"id":proposal.id,"status":"pending","base":proposal.plan.base,
        "changes":proposal.plan.changes.iter().map(|c|&c.path).collect::<Vec<_>>(),
        "approvals":proposal.effects.iter().filter(|e|e.changed).count()});
    let mut pending = editor.proposals.lock()?;
    if pending.len() >= 16 || pending.values().filter(|p| p.review.device == id).count() >= 4 {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    pending.insert(
        proposal.id.clone(),
        Pending {
            created: Instant::now(),
            change,
            review: Arc::new(proposal),
        },
    );
    Ok(result)
}

async fn admin(hub: &AppState, headers: &HeaderMap) -> HttpResult<String> {
    let s = hub.security()?;
    if s.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    s.admin(headers).await
}

async fn list(State(hub): State<AppState>, headers: HeaderMap) -> HttpResult<Json<Vec<Value>>> {
    admin(&hub, &headers).await?;
    let pending = hub
        .editor()?
        .proposals
        .lock()?
        .values()
        .map(|p| serde_json::to_value(p.review.as_ref()).map_err(|_| INTERNAL))
        .collect::<HttpResult<Vec<_>>>()?;
    Ok(Json(pending))
}

fn consume(store: &Proposals, input: &McpDecision) -> HttpResult<Pending> {
    let mut pending = store.lock()?;
    let item = pending.get(&input.id).ok_or(StatusCode::CONFLICT)?;
    if item.review.plan.token != input.token {
        return Err(StatusCode::CONFLICT);
    }
    if input.accept {
        let mut approved = input.approved.clone();
        approved.sort_unstable();
        if approved.into_iter().ne(item
            .review
            .effects
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.changed.then_some(i)))
        {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    pending.remove(&input.id).ok_or(StatusCode::CONFLICT)
}

async fn decide(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<McpDecision>,
) -> HttpResult<StatusCode> {
    let actor = admin(&hub, &headers).await?;
    let editor = hub.editor()?;
    let item = consume(&editor.proposals, &input)?;
    let security = hub.security()?;
    let device = &item.review.device;
    if !input.accept {
        security
            .audit(&format!("mcp.reject:{device}:{}", input.id), &actor)
            .await?;
        return Ok(StatusCode::NO_CONTENT);
    }
    let source = security.mcp_active(device).await?;
    if !source.scopes.contains(&Scope::McpEdit) {
        return Err(StatusCode::FORBIDDEN);
    }
    let author = format!("{actor} for MCP {device}");
    let revision = match item.change {
        Change::Config(draft) => {
            let apply = ConfigApply {
                base: draft.base,
                config: draft.config,
                token: input.token,
                message: format!("Approve MCP proposal {}", input.id),
            };
            editor
                .work(move |data| data.ws.apply(&apply, &author))
                .await?
        }
        Change::Template(request) => {
            let package = templates::download(&hub, &request).await?;
            admin(&hub, &headers).await?;
            security.mcp_active(device).await?;
            let approval = TemplateApproval {
                request,
                token: input.token,
                approved: input.approved,
            };
            editor
                .work(move |data| Ok(package.apply(&mut data.ws, &approval, &author)))
                .await?
                .map_err(templates::status)?
        }
    };
    security
        .audit(
            &format!("mcp.approve:{device}:{}:{revision}", input.id),
            &actor,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
