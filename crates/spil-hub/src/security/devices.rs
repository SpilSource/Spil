use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use spil_model::id::{ButtonId, ProfileId};
use spil_protocol::Scope;
use sqlx::{Sqlite, SqlitePool, Transaction};
use tokio::sync::broadcast;
use uuid::Uuid;

use super::{HttpResult, internal};
use crate::api::devices::{DeviceInfo, DeviceUpdate, PairOptions};

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn surface(scopes: &[Scope], profiles: &[String], buttons: &[String]) -> bool {
    matches!(
        scopes,
        [Scope::SurfacePress]
            | [Scope::SurfacePress, Scope::SurfaceEdit]
            | [Scope::SurfaceEdit, Scope::SurfacePress]
    ) && profiles.len() <= 64
        && profiles.iter().all(|s| s.parse::<ProfileId>().is_ok())
        && buttons.len() <= 256
        && buttons.iter().all(|s| s.parse::<ButtonId>().is_ok())
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 96 && !name.contains(char::is_control)
}

impl PairOptions {
    pub(super) fn validate(&self, machines: &[String]) -> HttpResult<()> {
        let valid = if self.scopes == [Scope::Agent] {
            machines.contains(&self.name) && self.profiles.is_empty() && self.buttons.is_empty()
        } else {
            valid_name(&self.name) && surface(&self.scopes, &self.profiles, &self.buttons)
        };
        valid.then_some(()).ok_or(StatusCode::BAD_REQUEST)
    }

    pub(super) fn admin() -> Self {
        Self {
            name: "Administrator".into(),
            scopes: vec![Scope::Admin, Scope::SurfacePress, Scope::SurfaceEdit],
            profiles: vec![],
            buttons: vec![],
        }
    }
}

pub(super) struct Devices {
    pub(super) db: SqlitePool,
    changed: broadcast::Sender<String>,
}

pub(super) enum TokenKind {
    Surface,
    Mcp,
}

pub(super) enum McpLookup<'a> {
    Digest(&'a str),
    Device(&'a str),
}

pub(crate) struct Lease {
    pub(crate) device: DeviceInfo,
    changes: broadcast::Receiver<String>,
}

impl Lease {
    pub(crate) async fn invalidated(&mut self) {
        let changed = async {
            while let Ok(id) = self.changes.recv().await {
                if id == self.device.id {
                    break;
                }
            }
        };
        // A slow reader that missed a revocation must also reauthenticate.
        if self.device.scopes.contains(&Scope::Agent) {
            changed.await;
        } else {
            let _ = tokio::time::timeout(Duration::from_secs(300), changed).await;
        }
    }
}

type Tx<'a> = Transaction<'a, Sqlite>;

pub(super) async fn audit(tx: &mut Tx<'_>, event: &str, device: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO audit(at,event,device) VALUES (unixepoch(),?,?)")
        .bind(event)
        .bind(device)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl Devices {
    pub(super) async fn open(db: SqlitePool) -> Result<Self, sqlx::Error> {
        sqlx::raw_sql(
            "CREATE TABLE IF NOT EXISTS devices (
                id TEXT PRIMARY KEY NOT NULL, info TEXT NOT NULL, cert TEXT UNIQUE,
                seen INTEGER NOT NULL, version TEXT NOT NULL DEFAULT '', latency INTEGER
            );
            CREATE TABLE IF NOT EXISTS surface_tokens (
                digest TEXT PRIMARY KEY NOT NULL, device TEXT NOT NULL UNIQUE REFERENCES devices(id)
            );
            CREATE TABLE IF NOT EXISTS mcp_tokens (
                digest TEXT PRIMARY KEY NOT NULL, device TEXT NOT NULL UNIQUE REFERENCES devices(id)
            );
            CREATE UNIQUE INDEX IF NOT EXISTS active_machine ON devices(json_extract(info,'$.name'))
                WHERE cert IS NOT NULL AND json_extract(info,'$.revoked') = 0;
            CREATE TABLE IF NOT EXISTS audit (
                id INTEGER PRIMARY KEY, at INTEGER NOT NULL, event TEXT NOT NULL, device TEXT NOT NULL
            );"
        ).execute(&db).await?;
        sqlx::raw_sql(super::updates::SCHEMA).execute(&db).await?;
        Ok(Self {
            db,
            changed: broadcast::Sender::new(128),
        })
    }

    pub(super) async fn record(&self, event: &str, id: &str) -> HttpResult<()> {
        let mut tx = self.db.begin().await.map_err(internal)?;
        audit(&mut tx, event, id).await.map_err(internal)?;
        tx.commit().await.map_err(internal)
    }

    pub(super) async fn enroll(
        &self,
        opts: PairOptions,
        cert: Option<String>,
    ) -> HttpResult<String> {
        self.register(opts, cert, None).await
    }

    pub(super) async fn issue_token(
        &self,
        opts: PairOptions,
        kind: TokenKind,
    ) -> HttpResult<(String, String)> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(internal)?;
        let token = BASE64_URL_SAFE_NO_PAD.encode(bytes);
        let digest = spil_pki::fingerprint(token.as_bytes());
        let id = self.register(opts, None, Some((kind, digest))).await?;
        Ok((id, token))
    }

    async fn register(
        &self,
        opts: PairOptions,
        cert: Option<String>,
        token: Option<(TokenKind, String)>,
    ) -> HttpResult<String> {
        let id = Uuid::new_v4().to_string();
        let admin = opts.scopes.contains(&Scope::Admin);
        let device = DeviceInfo {
            id: id.clone(),
            name: opts.name,
            scopes: opts.scopes,
            profiles: opts.profiles,
            buttons: opts.buttons,
            last_seen: now(),
            version: String::new(),
            latency_ms: None,
            cache_bytes: None,
            revoked: false,
        };
        let mut tx = self.db.begin().await.map_err(internal)?;
        sqlx::query("INSERT INTO devices(id,info,cert,seen) VALUES(?,?,?,unixepoch())")
            .bind(&id)
            .bind(serde_json::to_string(&device).map_err(internal)?)
            .bind(cert)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                if e.as_database_error()
                    .is_some_and(|e| e.is_unique_violation())
                {
                    StatusCode::CONFLICT
                } else {
                    internal(e)
                }
            })?;
        let mut event = if admin {
            "admin.login"
        } else {
            "pair.complete"
        };
        if let Some((kind, digest)) = token {
            let insert = match kind {
                TokenKind::Surface => "INSERT INTO surface_tokens(digest,device) VALUES(?,?)",
                TokenKind::Mcp => {
                    event = "mcp.issue";
                    "INSERT INTO mcp_tokens(digest,device) VALUES(?,?)"
                }
            };
            sqlx::query(insert)
                .bind(digest)
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(internal)?;
        }
        audit(&mut tx, event, &id).await.map_err(internal)?;
        tx.commit().await.map_err(internal)?;
        Ok(id)
    }

    pub(super) async fn list(&self) -> HttpResult<Vec<DeviceInfo>> {
        sqlx::query_scalar::<_,String>("SELECT json_set(info,'$.version',version,'$.last_seen',seen,'$.latency_ms',latency) FROM devices ORDER BY seen DESC,id")
            .fetch_all(&self.db).await.map_err(internal)?.iter()
            .map(|s|serde_json::from_str(s).map_err(internal)).collect()
    }

    pub(super) async fn lease(&self, id: &str) -> HttpResult<Lease> {
        let changes = self.changed.subscribe();
        let info:Option<String>=sqlx::query_scalar("SELECT json_set(info,'$.version',version,'$.last_seen',seen,'$.latency_ms',latency) FROM devices WHERE id=?")
            .bind(id).fetch_optional(&self.db).await.map_err(internal)?;
        let device: DeviceInfo =
            serde_json::from_str(&info.ok_or(StatusCode::UNAUTHORIZED)?).map_err(internal)?;
        if device.revoked {
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(Lease { device, changes })
    }

    pub(super) async fn certificate(&self, cert: &str) -> HttpResult<Lease> {
        let id: String = sqlx::query_scalar("SELECT id FROM devices WHERE cert=?")
            .bind(cert)
            .fetch_optional(&self.db)
            .await
            .map_err(internal)?
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let lease = self.lease(&id).await?;
        if lease.device.scopes != [Scope::Agent] {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(lease)
    }

    pub(super) async fn surface_token(&self, token: &str) -> HttpResult<Lease> {
        if token.len() != 43 {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let id: String = sqlx::query_scalar("SELECT device FROM surface_tokens WHERE digest=?")
            .bind(spil_pki::fingerprint(token.as_bytes()))
            .fetch_optional(&self.db)
            .await
            .map_err(internal)?
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let lease = self.lease(&id).await?;
        if lease.device.scopes != [Scope::SurfacePress] {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(lease)
    }

    pub(super) async fn mcp(&self, lookup: McpLookup<'_>) -> HttpResult<DeviceInfo> {
        let (query, key) = match lookup {
            McpLookup::Digest(digest) => (
                "SELECT info FROM devices JOIN mcp_tokens ON device=id WHERE digest=?",
                digest,
            ),
            McpLookup::Device(id) => (
                "SELECT info FROM devices JOIN mcp_tokens ON device=id WHERE device=?",
                id,
            ),
        };
        let info: String = sqlx::query_scalar(query)
            .bind(key)
            .fetch_optional(&self.db)
            .await
            .map_err(internal)?
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let device: DeviceInfo = serde_json::from_str(&info).map_err(internal)?;
        if device.revoked || !super::mcp::valid_scopes(&device.scopes) {
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(device)
    }

    pub(super) async fn seen(
        &self,
        id: &str,
        version: &str,
        latency: Option<u32>,
    ) -> HttpResult<()> {
        if version.len() > 64 || version.contains(char::is_control) {
            return Err(StatusCode::BAD_REQUEST);
        }
        sqlx::query("UPDATE devices SET seen=unixepoch(),version=?,latency=? WHERE id=?")
            .bind(version)
            .bind(latency)
            .bind(id)
            .execute(&self.db)
            .await
            .map_err(internal)?;
        Ok(())
    }

    pub(super) async fn change(&self, id: &str, update: Option<DeviceUpdate>) -> HttpResult<()> {
        let mut tx = self
            .db
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(internal)?;
        let info: String = sqlx::query_scalar("SELECT info FROM devices WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(internal)?
            .ok_or(StatusCode::NOT_FOUND)?;
        let mut device: DeviceInfo = serde_json::from_str(&info).map_err(internal)?;
        let event = if let Some(update) = update {
            let native: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM surface_tokens WHERE device=?)")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(internal)?;
            if device.revoked
                || (native && update.scopes != [Scope::SurfacePress])
                || !device.scopes.contains(&Scope::SurfacePress)
                || device.scopes.contains(&Scope::Admin)
                || !surface(&update.scopes, &update.profiles, &update.buttons)
            {
                return Err(StatusCode::BAD_REQUEST);
            }
            device.scopes = update.scopes;
            device.buttons = update.buttons;
            device.profiles = update.profiles;
            "device.permissions"
        } else {
            device.revoked = true;
            "device.revoke"
        };
        sqlx::query("UPDATE devices SET info=? WHERE id=?")
            .bind(serde_json::to_string(&device).map_err(internal)?)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(internal)?;
        audit(&mut tx, event, id).await.map_err(internal)?;
        tx.commit().await.map_err(internal)?;
        let _ = self.changed.send(id.to_owned());
        Ok(())
    }
}
