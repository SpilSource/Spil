use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use spil_assets::Store;
use spil_fetch::Fetcher;
use spil_model::asset::{AssetRef, AssetSourceKey};
use spil_resolve::{Audit, Error, Mode, Outcome, Report, Request};
use tokio::sync::Mutex;

use super::{
    AUDIT, HANDLE, INTERNAL, SourceEntry, SourcePlan, SourceRequest, config, display_source,
    redacted,
};
use crate::{AppState, security::HttpResult};

fn source_key(store: &Store, source: String) -> HttpResult<AssetSourceKey> {
    if source.contains(HANDLE) {
        return store
            .load_lock()
            .map_err(|_| INTERNAL)?
            .entries
            .into_keys()
            .find(|candidate| display_source(candidate) == source)
            .ok_or(StatusCode::CONFLICT);
    }
    let reference: AssetRef = serde_json::from_value(serde_json::Value::String(source))
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    reference.source_key().ok_or(StatusCode::BAD_REQUEST)
}

struct Review {
    source: String,
    report: Report,
    approved: bool,
}

impl Review {
    fn plan(self) -> SourcePlan {
        let report = self.report;
        let (blocked, message) = match report.outcome {
            Outcome::NeedsResolve | Outcome::Failed
                if !self.approved
                    && (report.outcome == Outcome::NeedsResolve || report.before.is_none()) =>
            {
                (
                    true,
                    "A permitted URL and host approval are required before resolving.",
                )
            }
            Outcome::NeedsResolve if report.host.is_none() => (false, "Ready to resolve."),
            Outcome::NeedsResolve => (
                false,
                "Needs resolve. The hub will contact this host when you apply.",
            ),
            Outcome::Unchanged => (false, "Unchanged."),
            Outcome::Resolved => (false, "Ready to resolve."),
            Outcome::Changed => (
                false,
                "Source changed. Review the new hash before applying.",
            ),
            Outcome::Failed | Outcome::Stale | Outcome::Fetching => (
                true,
                report
                    .reason
                    .as_deref()
                    .map(redacted)
                    .unwrap_or("Resolution failed. Check the source audit."),
            ),
        };
        SourcePlan {
            before: report.before.map(|asset| asset.hash),
            after: report.after.map(|asset| asset.hash),
            size: report.after.map(|asset| asset.size),
            host: report.host,
            message: message.into(),
            blocked,
        }
    }
}

pub(super) async fn plan(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SourceRequest>,
) -> HttpResult<Json<SourcePlan>> {
    let actor = hub.security()?.admin(&headers).await?;
    let mode = if input.refresh {
        Mode::CheckRefresh
    } else {
        Mode::Plan
    };
    Ok(Json(review(hub, actor, input, mode).await?.plan()))
}

pub(super) async fn apply(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SourceRequest>,
) -> HttpResult<Json<SourceEntry>> {
    let actor = hub.security()?.admin(&headers).await?;
    if input.refresh && input.expected.is_none() {
        hub.security()?
            .audit("asset_refresh_missing_hash", &actor)
            .await?;
        return Err(StatusCode::BAD_REQUEST);
    }
    let kind = input.kind;
    let mode = if input.refresh {
        Mode::Refresh
    } else {
        Mode::Apply
    };
    let result = review(hub, actor, input, mode).await?;
    let asset = result.report.after.ok_or(StatusCode::CONFLICT)?;
    Ok(Json(SourceEntry {
        source: result.source,
        kind,
        hash: asset.hash,
        size: asset.size,
    }))
}

async fn review(
    hub: AppState,
    actor: String,
    input: SourceRequest,
    mode: Mode,
) -> HttpResult<Review> {
    // Keep filesystem work and media validation off the async worker. Hold
    // the writer guard through publication even if the browser disconnects.
    static WRITER: Mutex<()> = Mutex::const_new(());
    static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let permit = WORKERS
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let guard = if matches!(mode, Mode::Apply | Mode::Refresh) {
        Some(WRITER.lock().await)
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        let _permit = permit;
        let private = hub.security()?.dir();
        let audio = hub.audio()?;
        let _publication = if matches!(mode, Mode::Apply | Mode::Refresh) {
            Some(spil_config::acquire(&audio.root).map_err(|_| StatusCode::CONFLICT)?)
        } else {
            None
        };
        let key = source_key(&audio.store, input.source)?;
        let mut requests = config::consumers(&audio.root, &key)?;
        // A preview describes the proposed bytes only. Authored pins also
        // constrain the previous lock, so keep them separate.
        let source = match &key {
            AssetSourceKey::Url(url) => AssetRef::Url {
                url: url.clone(),
                sha256: None,
            },
            AssetSourceKey::Path(path) => AssetRef::Path {
                path: path.clone(),
                sha256: None,
            },
        };
        let policy = config::policy(private)?;
        let approved = config::approved(&policy, &source);
        let request = Request {
            source,
            kind: input.kind,
        };
        if !requests.contains(&request) {
            requests.push(request);
        }
        let result = tokio::runtime::Handle::current().block_on(async {
            if mode == Mode::Plan {
                return spil_resolve::plan(&audio.store, &requests).await;
            }
            let mut audit = Audit::open(&private.join(AUDIT)).await?;
            let fetcher = Fetcher::new(policy).map_err(|_| Error::Conflict)?;
            spil_resolve::resolve_reviewed(
                &audio.store,
                &requests,
                mode,
                Some(&fetcher),
                &mut audit,
                &actor,
                input.expected,
            )
            .await
        });
        let report = match result {
            Ok(reports) => reports.into_iter().next().ok_or(INTERNAL)?,
            Err(Error::Rejected(reports)) if matches!(mode, Mode::Plan | Mode::CheckRefresh) => {
                reports
                    .into_iter()
                    .find(|r| matches!(r.outcome, Outcome::Failed | Outcome::Stale))
                    .ok_or(INTERNAL)?
            }
            Err(Error::Rejected(_) | Error::Conflict) => return Err(StatusCode::CONFLICT),
            Err(_) => return Err(INTERNAL),
        };
        Ok(Review {
            source: display_source(&key),
            report,
            approved,
        })
    })
    .await
    .map_err(|_| INTERNAL)?
}
