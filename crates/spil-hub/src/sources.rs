//! Admin-only provenance, review and resolution of vendored assets.

mod config;
mod contract;
mod review;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use spil_model::asset::{AssetKind, AssetSourceKey};
use spil_resolve::{Audit, Record};
use tokio::sync::Mutex;

use crate::{AppState, security::HttpResult};
pub(crate) use contract::export;
use contract::*;

const AUDIT: &str = "assets-audit.db";
const INTERNAL: StatusCode = StatusCode::INTERNAL_SERVER_ERROR;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/sources", get(list))
        .route("/api/sources/approve", post(approve))
        .route("/api/sources/plan", post(review::plan))
        .route("/api/sources/apply", post(review::apply))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

// Keep distinct query-bearing lock keys selectable without sending their
// query values to the browser. Review resolves these handles against the lock.
const HANDLE: &str = "?spil-source=";

fn display_source(key: &AssetSourceKey) -> String {
    match key {
        AssetSourceKey::Path(path) => path.as_str().to_owned(),
        AssetSourceKey::Url(url) => match url.as_str().split_once('?') {
            None => url.to_string(),
            Some((base, _)) => format!(
                "{base}{HANDLE}{}",
                spil_assets::hash(url.as_str().as_bytes()).hex()
            ),
        },
    }
}

fn redacted(value: &str) -> &str {
    value.split_once('?').map_or(value, |(prefix, _)| prefix)
}

fn audit_line(record: Record) -> String {
    let report = record.report;
    let mut line = format!(
        "{} · {} · {:?} · {} · {:?}",
        record.at,
        record.actor,
        record.mode,
        redacted(&report.source),
        report.outcome
    );
    if let Some(asset) = report.after {
        line.push_str(&format!(
            " · {} ({} bytes, {:?})",
            asset.hash, asset.size, asset.media_type
        ));
    }
    for detail in report.reason.iter().chain(&report.trace) {
        line.push_str(" · ");
        line.push_str(redacted(detail));
    }
    line
}

async fn list(State(hub): State<AppState>, headers: HeaderMap) -> HttpResult<Json<AssetSources>> {
    let security = hub.security()?;
    security.admin(&headers).await?;
    let private = security.dir().to_owned();
    let audio = hub.audio()?.clone();
    let (approved_hosts, entries) = tokio::task::spawn_blocking(move || {
        let policy = config::policy(&private)?;
        let lock = audio.store.load_lock().map_err(|_| INTERNAL)?;
        let entries = lock
            .entries
            .iter()
            .map(|(key, entry)| SourceEntry {
                source: display_source(key),
                // The v1 lock records sniffed media, not the original visual use.
                kind: if AssetKind::Sound.accepts(entry.media_type) {
                    AssetKind::Sound
                } else {
                    AssetKind::Icon
                },
                hash: entry.sha256,
                size: entry.size,
            })
            .collect();
        Ok::<_, StatusCode>((policy.approved_hosts, entries))
    })
    .await
    .map_err(|_| INTERNAL)??;
    let mut journal = Audit::open(&security.dir().join(AUDIT))
        .await
        .map_err(|_| INTERNAL)?;
    let audit = journal
        .recent(100)
        .await
        .map_err(|_| INTERNAL)?
        .into_iter()
        .map(audit_line)
        .collect();
    Ok(Json(AssetSources {
        approved_hosts,
        entries,
        audit,
    }))
}

async fn approve(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SourceApproval>,
) -> HttpResult<StatusCode> {
    static APPROVALS: Mutex<()> = Mutex::const_new(());
    let security = hub.security()?;
    let id = security.admin(&headers).await?;
    let guard = APPROVALS.lock().await;
    let private = security.dir().to_owned();
    let (private, mut policy) =
        tokio::task::spawn_blocking(move || config::policy(&private).map(|p| (private, p)))
            .await
            .map_err(|_| INTERNAL)??;
    let host = match config::approve(&mut policy, &input.host) {
        Ok(host) => host,
        Err(status) => {
            security.audit("asset_host_denied", &id).await?;
            return Err(status);
        }
    };
    security
        .audit(&format!("asset_host_approved:{host}"), &id)
        .await?;
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        config::save(&private, &policy)
    })
    .await
    .map_err(|_| INTERNAL)??;
    Ok(StatusCode::NO_CONTENT)
}
