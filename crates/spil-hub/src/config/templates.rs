use super::*;
use spil_model::id::ProfileId;
use spil_templates::{
    Download, Error as TemplateError, TemplateApproval, TemplateInfo, TemplateRequest,
    TemplateReview,
};

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
struct TemplateSource {
    source: String,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
struct TemplateExport {
    profile: ProfileId,
    name: String,
}

pub(super) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    TemplateSource::export_all(cfg)?;
    TemplateExport::export_all(cfg)?;
    spil_templates::export_typescript(cfg)
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/templates/inspect", post(inspect))
        .route("/api/templates/plan", post(plan))
        .route("/api/templates/apply", post(apply))
        .route("/api/templates/export", post(export_profile))
        .layer(DefaultBodyLimit::max(1024 * 1024))
}

async fn admin(hub: &AppState, headers: &HeaderMap) -> HttpResult<String> {
    let security = hub.security()?;
    if security.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    let id = security.admin(headers).await?;
    security.limit("template", 60).await?;
    Ok(id)
}

pub(super) fn status(error: TemplateError) -> StatusCode {
    match error {
        TemplateError::Changed
        | TemplateError::Identity
        | TemplateError::Merge(_)
        | TemplateError::Workspace(Error::Conflict | Error::Busy) => StatusCode::CONFLICT,
        TemplateError::Approval => StatusCode::FORBIDDEN,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

async fn fetch<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, TemplateError> + Send + 'static,
) -> HttpResult<T> {
    static READERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let permit = READERS
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work().map_err(status)
    })
    .await
    .map_err(|_| INTERNAL)?
}

async fn inspect(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<TemplateSource>,
) -> HttpResult<Json<TemplateInfo>> {
    admin(&hub, &headers).await?;
    fetch(move || spil_templates::inspect(&input.source))
        .await
        .map(Json)
}

pub(super) async fn download(hub: &AppState, input: &TemplateRequest) -> HttpResult<Download> {
    if hub.editor()?.active.borrow().id != input.base {
        return Err(StatusCode::CONFLICT);
    }
    let request = input.clone();
    fetch(move || Download::fetch(&request)).await
}

async fn plan(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<TemplateRequest>,
) -> HttpResult<Json<TemplateReview>> {
    admin(&hub, &headers).await?;
    let package = download(&hub, &input).await?;
    let base = input.base.clone();
    let result = hub
        .editor()?
        .work(move |data| Ok(package.plan(&data.ws, &input)))
        .await?;
    match result {
        Err(
            error @ (TemplateError::Merge(_)
            | TemplateError::Input(_)
            | TemplateError::Namespace(_)
            | TemplateError::Identity),
        ) => Ok(Json(TemplateReview {
            plan: ConfigPlan {
                base,
                token: String::new(),
                changes: vec![],
                assets: vec![],
                errors: vec![error.to_string()],
            },
            effects: vec![],
        })),
        other => other.map(Json).map_err(status),
    }
}

async fn apply(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<TemplateApproval>,
) -> HttpResult<StatusCode> {
    let actor = admin(&hub, &headers).await?;
    let package = download(&hub, &input.request).await?;
    // A revocation while fetching must also cancel this write.
    let id = hub.security()?.admin(&headers).await?;
    let revision = hub
        .editor()?
        .work(move |data| Ok(package.apply(&mut data.ws, &input, &actor)))
        .await?
        .map_err(status)?;
    hub.security()?
        .audit(&format!("template.apply:{revision}"), &id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn export_profile(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<TemplateExport>,
) -> HttpResult<Json<BTreeMap<String, String>>> {
    admin(&hub, &headers).await?;
    hub.editor()?
        .work(move |data| {
            spil_templates::export::export(data.ws.config(), &input.profile, &input.name)
                .map(Json)
                .map_err(|e| Error::Invalid(e.to_string()))
        })
        .await
}
