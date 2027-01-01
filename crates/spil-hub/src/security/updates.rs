//! The mirror accepts only configured release signatures. It never follows
//! release URLs or supplies an executable chosen by an agent.
use super::{AppState, HttpResult, HubSecurity, TlsPeer, internal};
use axum::{
    Extension, Json, Router,
    extract::{Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde::{Deserialize, Serialize};
use spil_protocol::Scope;
use spil_update::{Kind, MAX_SIZE, SignedRelease, UpdateOffer, UpdatePolicy};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::Semaphore;
use ts_rs::TS;

const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const STALE: StatusCode = StatusCode::CONFLICT;
static TRANSFERS: Semaphore = Semaphore::const_new(2);

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS update_releases (
  kind TEXT NOT NULL, target TEXT NOT NULL, manifest TEXT NOT NULL, data BLOB NOT NULL,
  PRIMARY KEY(kind,target)
);
CREATE TABLE IF NOT EXISTS update_policy (
  id TEXT PRIMARY KEY NOT NULL REFERENCES devices(id), policy TEXT NOT NULL,
  approved TEXT
);";

#[derive(Serialize, TS)]
struct UpdateDashboard {
    enabled: bool,
    version: String,
    releases: Vec<SignedRelease>,
    images: BTreeMap<String, String>,
    policies: BTreeMap<String, UpdatePolicy>,
}
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
struct UpdateSetting {
    id: String,
    policy: UpdatePolicy,
}
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
struct UpdateInstall {
    id: String,
    sha256: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    target: String,
    sha256: Option<String>,
}

pub(crate) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    UpdateDashboard::export_all(cfg)?;
    UpdateSetting::export_all(cfg)?;
    UpdateInstall::export_all(cfg)
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/updates", get(dashboard))
        .route("/api/updates/policy", post(policy))
        .route("/api/updates/install", post(install))
        .route("/api/updates/mirror", post(mirror))
        .route("/api/agent/update", get(offer))
        .route("/api/agent/update/download", get(download))
}

async fn admin(hub: &AppState, headers: &HeaderMap) -> HttpResult<(Arc<HubSecurity>, String)> {
    let s = hub.security()?;
    if s.insecure {
        return Err(FORBIDDEN);
    }
    let id = s.admin(headers).await?;
    Ok((s.clone(), id))
}

fn key() -> HttpResult<&'static str> {
    spil_update::public_key().map_err(|_| FORBIDDEN)
}

fn verified(json: &str) -> HttpResult<SignedRelease> {
    let release: SignedRelease = serde_json::from_str(json).map_err(internal)?;
    release.verify_metadata(key()?).map_err(|_| INVALID)?;
    Ok(release)
}

async fn dashboard(
    State(hub): State<AppState>,
    headers: HeaderMap,
) -> HttpResult<Json<UpdateDashboard>> {
    let (s, _) = admin(&hub, &headers).await?;
    let db = &s.devices.db;
    let mut result = UpdateDashboard {
        enabled: key().is_ok(),
        version: env!("CARGO_PKG_VERSION").into(),
        releases: vec![],
        images: BTreeMap::new(),
        policies: BTreeMap::new(),
    };
    for (id, policy) in sqlx::query_as::<_, (String, String)>("SELECT id,policy FROM update_policy")
        .fetch_all(db)
        .await
        .map_err(internal)?
    {
        result
            .policies
            .insert(id, serde_json::from_str(&policy).map_err(internal)?);
    }
    if result.enabled {
        let rows=sqlx::query_as::<_,(String,Option<Vec<u8>>)>("SELECT manifest,CASE WHEN kind='image' AND length(data)<=512 THEN data END FROM update_releases ORDER BY kind,target").fetch_all(db).await.map_err(internal)?;
        for (json, data) in rows {
            let Ok(release) = verified(&json) else {
                continue;
            };
            if let Some(data) = data {
                release.verify(key()?, &data).map_err(|_| INVALID)?;
                result
                    .images
                    .insert(release.target.clone(), image(&data)?.into());
            }
            result.releases.push(release);
        }
    }
    Ok(Json(result))
}

fn image(bytes: &[u8]) -> HttpResult<&str> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| INVALID)?
        .trim_end_matches('\n');
    let (name, digest) = text.split_once("@sha256:").ok_or(INVALID)?;
    if bytes.len() > 512
        || name.is_empty()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-/:".contains(&c))
        || digest.len() != 64
        || !digest.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return Err(INVALID);
    }
    Ok(text)
}

async fn agent(s: &HubSecurity, id: &str) -> HttpResult<()> {
    if s.devices.lease(id).await?.device.scopes != [Scope::Agent] {
        return Err(FORBIDDEN);
    }
    Ok(())
}

async fn policy(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<UpdateSetting>,
) -> HttpResult<StatusCode> {
    let (s, actor) = admin(&hub, &headers).await?;
    agent(&s, &input.id).await?;
    let mut tx = s.devices.db.begin().await.map_err(internal)?;
    sqlx::query("INSERT INTO update_policy(id,policy) VALUES(?,?) ON CONFLICT(id) DO UPDATE SET policy=excluded.policy,approved=NULL")
        .bind(&input.id).bind(serde_json::to_string(&input.policy).map_err(internal)?).execute(&mut *tx).await.map_err(internal)?;
    super::devices::audit(
        &mut tx,
        &format!("update.policy:{}:{:?}", input.id, input.policy),
        &actor,
    )
    .await
    .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn install(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<UpdateInstall>,
) -> HttpResult<StatusCode> {
    let (s, actor) = admin(&hub, &headers).await?;
    agent(&s, &input.id).await?;
    let mut tx = s
        .devices
        .db
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(internal)?;
    let json:String=sqlx::query_scalar("SELECT manifest FROM update_releases WHERE kind='agent' AND json_extract(manifest,'$.sha256')=?")
        .bind(&input.sha256).fetch_optional(&mut *tx).await.map_err(internal)?.ok_or(STALE)?;
    let release = verified(&json)?;
    sqlx::query("INSERT INTO update_policy(id,policy,approved) VALUES(?,'\"notify\"',?) ON CONFLICT(id) DO UPDATE SET approved=excluded.approved")
        .bind(&input.id).bind(&release.sha256).execute(&mut *tx).await.map_err(internal)?;
    super::devices::audit(
        &mut tx,
        &format!("update.approve:{}:{}", input.id, release.sha256),
        &actor,
    )
    .await
    .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn mirror(State(hub): State<AppState>, request: Request) -> HttpResult<StatusCode> {
    let (parts, body) = request.into_parts();
    let (s, actor) = admin(&hub, &parts.headers).await?;
    let key = key()?;
    s.limit("update.mirror", 12).await?;
    let _permit = TRANSFERS
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let encoded = parts
        .headers
        .get("x-spil-release")
        .filter(|h| h.len() <= 5464)
        .ok_or(INVALID)?;
    let release: SignedRelease =
        serde_json::from_slice(&BASE64_STANDARD.decode(encoded).map_err(|_| INVALID)?)
            .map_err(|_| INVALID)?;
    release.verify_metadata(key).map_err(|_| INVALID)?;
    if release.kind == Kind::Package
        || !matches!(
            release.target.as_str(),
            "linux-x86_64"
                | "linux-aarch64"
                | "windows-x86_64"
                | "windows-aarch64"
                | "macos-x86_64"
                | "macos-aarch64"
        )
    {
        return Err(INVALID);
    }
    let bytes = tokio::time::timeout(
        Duration::from_secs(120),
        axum::body::to_bytes(body, MAX_SIZE as usize),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let data = bytes.to_vec();
    let (release, data) = tokio::task::spawn_blocking(move || {
        release.verify(key, &data).map_err(|_| INVALID)?;
        if release.kind == Kind::Image {
            image(&data)?;
        }
        Ok::<_, StatusCode>((release, data))
    })
    .await
    .map_err(internal)??;
    s.admin(&parts.headers).await?;
    let mut tx = s
        .devices
        .db
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(internal)?;
    let kind = release.kind.name();
    let previous: Option<String> =
        sqlx::query_scalar("SELECT manifest FROM update_releases WHERE kind=? AND target=?")
            .bind(kind)
            .bind(&release.target)
            .fetch_optional(&mut *tx)
            .await
            .map_err(internal)?;
    if let Some(json) = previous
        && let Ok(old) = verified(&json)
        && !release.newer_than(&old.version).map_err(|_| INVALID)?
    {
        return Err(STALE);
    }
    sqlx::query(
        "INSERT OR REPLACE INTO update_releases(kind,target,manifest,data) VALUES(?,?,?,?)",
    )
    .bind(kind)
    .bind(&release.target)
    .bind(serde_json::to_string(&release).map_err(internal)?)
    .bind(data)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    super::devices::audit(
        &mut tx,
        &format!(
            "update.mirror:{kind}:{}:{}",
            release.target, release.version
        ),
        &actor,
    )
    .await
    .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn current(s: &HubSecurity, id: &str, target: &str) -> HttpResult<UpdateOffer> {
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT policy,approved FROM update_policy WHERE id=?")
            .bind(id)
            .fetch_optional(&s.devices.db)
            .await
            .map_err(internal)?;
    let (policy, approved) = match row {
        Some((p, a)) => (serde_json::from_str(&p).map_err(internal)?, a),
        None => (UpdatePolicy::Notify, None),
    };
    let json: Option<String> =
        sqlx::query_scalar("SELECT manifest FROM update_releases WHERE kind='agent' AND target=?")
            .bind(target)
            .fetch_optional(&s.devices.db)
            .await
            .map_err(internal)?;
    let release = json.as_deref().map(verified).transpose()?;
    let approved = release
        .as_ref()
        .is_some_and(|r| approved.as_ref() == Some(&r.sha256));
    Ok(UpdateOffer {
        policy,
        release,
        approved,
    })
}

async fn offer(
    State(hub): State<AppState>,
    Extension(peer): Extension<TlsPeer>,
    Query(query): Query<Target>,
) -> HttpResult<Json<UpdateOffer>> {
    let s = hub.security()?;
    let lease = s.certificate(&peer).await?;
    current(s, &lease.device.id, &query.target).await.map(Json)
}

async fn download(
    State(hub): State<AppState>,
    Extension(peer): Extension<TlsPeer>,
    Query(query): Query<Target>,
) -> HttpResult<Response> {
    let s = hub.security()?;
    let device = s.certificate(&peer).await?.device;
    let _permit = TRANSFERS
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let offer = current(s, &device.id, &query.target).await?;
    if !offer.approved && offer.policy != UpdatePolicy::Auto {
        return Err(FORBIDDEN);
    }
    let release = offer.release.ok_or(STALE)?;
    if release.kind != Kind::Agent
        || release.target != query.target
        || query.sha256.as_ref() != Some(&release.sha256)
    {
        return Err(STALE);
    }
    let data:Vec<u8>=sqlx::query_scalar("SELECT data FROM update_releases WHERE kind='agent' AND target=? AND json_extract(manifest,'$.sha256')=?")
        .bind(&query.target).bind(&release.sha256).fetch_optional(&s.devices.db).await.map_err(internal)?.ok_or(STALE)?;
    let data = tokio::task::spawn_blocking(move || {
        release.verify(key()?, &data).map_err(|_| INVALID)?;
        Ok::<_, StatusCode>(data)
    })
    .await
    .map_err(internal)??;
    s.certificate(&peer).await?;
    s.audit(&format!("update.download:{}", query.target), &device.id)
        .await?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response())
}
