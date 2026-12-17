use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::time::Instant;
use url::Url;
use uuid::Uuid;
use webauthn_rs::prelude::{
    Passkey, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Webauthn, WebauthnBuilder,
};

use crate::Error;

const TIMEOUT: Duration = Duration::from_secs(180);
const MAX_PENDING: usize = 64;

enum Ceremony {
    Register {
        device: String,
        state: PasskeyRegistration,
    },
    Login {
        state: PasskeyAuthentication,
        records: Vec<(Vec<u8>, String)>,
    },
}

/// One hub admin, with a persistent WebAuthn user handle per relying party.
/// Clones share pending ceremonies; reopening invalidates outstanding challenges.
#[derive(Clone)]
pub struct Passkeys {
    pool: SqlitePool,
    webauthn: Webauthn,
    rp: String,
    admin: Uuid,
    pending: Arc<Mutex<HashMap<String, (Instant, Ceremony)>>>,
}

impl fmt::Debug for Passkeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Passkeys").finish_non_exhaustive()
    }
}

impl Passkeys {
    pub async fn open(pool: SqlitePool, origin: &str) -> Result<Self, Error> {
        let url = Url::parse(origin).map_err(|_| Error::Origin)?;
        let rp = url.domain().ok_or(Error::Origin)?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !rp.contains('.')
            || rp.ends_with(".localhost")
            || rp.len() > 253
            || !rp.split('.').all(valid_label)
        {
            return Err(Error::Origin);
        }
        let webauthn = WebauthnBuilder::new(rp, &url)
            .map_err(|_| Error::Origin)?
            .rp_name("Spil")
            .timeout(TIMEOUT)
            .build()
            .map_err(|_| Error::Origin)?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS passkey_admin (
            rp TEXT PRIMARY KEY NOT NULL, handle TEXT NOT NULL)",
        )
        .execute(&pool)
        .await?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS admin_passkeys (
            rp TEXT NOT NULL, id BLOB NOT NULL, credential TEXT NOT NULL, PRIMARY KEY (rp, id))",
        )
        .execute(&pool)
        .await?;
        sqlx::query("INSERT INTO passkey_admin (rp, handle) VALUES (?, ?) ON CONFLICT DO NOTHING")
            .bind(rp)
            .bind(Uuid::new_v4().to_string())
            .execute(&pool)
            .await?;
        let handle: String = sqlx::query_scalar("SELECT handle FROM passkey_admin WHERE rp = ?")
            .bind(rp)
            .fetch_one(&pool)
            .await?;
        Ok(Self {
            pool,
            webauthn,
            rp: rp.to_owned(),
            admin: Uuid::parse_str(&handle).map_err(|_| Error::Storage)?,
            pending: Arc::default(),
        })
    }

    fn start(&self, ceremony: Ceremony, options: Value) -> Result<Value, Error> {
        let mut pending = self.pending.lock().map_err(|_| Error::Storage)?;
        let now = Instant::now();
        pending.retain(|_, (expires, _)| *expires > now);
        if pending.len() >= MAX_PENDING {
            return Err(Error::Busy);
        }
        let id = Uuid::new_v4().to_string();
        pending.insert(id.clone(), (now + TIMEOUT, ceremony));
        Ok(json!({"challenge_id": id, "options": options}))
    }

    // Consume the server-side state before parsing any client-controlled credential.
    fn take(&self, response: &Value) -> Result<Ceremony, Error> {
        let id = response["challenge_id"].as_str().ok_or(Error::Passkey)?;
        self.pending
            .lock()
            .map_err(|_| Error::Storage)?
            .remove(id)
            .filter(|(expires, _)| *expires > Instant::now())
            .map(|(_, ceremony)| ceremony)
            .ok_or(Error::Passkey)
    }

    pub async fn start_register(&self, device: &str) -> Result<Value, Error> {
        if device.is_empty() || device.len() > 256 {
            return Err(Error::Passkey);
        }
        let excluded = sqlx::query_scalar("SELECT id FROM admin_passkeys WHERE rp = ?")
            .bind(&self.rp)
            .fetch_all(&self.pool)
            .await?;
        let (options, state) = self
            .webauthn
            .start_passkey_registration(self.admin, "admin", "Spil admin", Some(excluded))
            .map_err(|_| Error::Passkey)?;
        self.start(
            Ceremony::Register {
                device: device.to_owned(),
                state,
            },
            serde_json::to_value(options.public_key).map_err(|_| Error::Passkey)?,
        )
    }

    pub async fn finish_register(&self, device: &str, mut credential: Value) -> Result<(), Error> {
        let Ceremony::Register {
            device: owner,
            state,
        } = self.take(&credential)?
        else {
            return Err(Error::Passkey);
        };
        if owner != device {
            return Err(Error::Passkey);
        }
        let response: RegisterPublicKeyCredential =
            serde_json::from_value(credential["credential"].take()).map_err(|_| Error::Passkey)?;
        check_id(&response.type_, &response.id, &response.raw_id)?;
        let passkey = self
            .webauthn
            .finish_passkey_registration(&response, &state)
            .map_err(|_| Error::Passkey)?;
        if passkey.cred_id() != &response.raw_id {
            return Err(Error::Passkey);
        }
        sqlx::query("INSERT INTO admin_passkeys (rp, id, credential) VALUES (?, ?, ?)")
            .bind(&self.rp)
            .bind(passkey.cred_id())
            .bind(serde_json::to_string(&passkey).map_err(|_| Error::Storage)?)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn start_login(&self) -> Result<Value, Error> {
        let records: Vec<(Vec<u8>, String)> =
            sqlx::query_as("SELECT id, credential FROM admin_passkeys WHERE rp = ?")
                .bind(&self.rp)
                .fetch_all(&self.pool)
                .await?;
        if records.is_empty() {
            return Err(Error::Passkey);
        }
        let keys = records
            .iter()
            .map(|(_, record)| serde_json::from_str(record))
            .collect::<Result<Vec<Passkey>, _>>()
            .map_err(|_| Error::Storage)?;
        let (options, state) = self
            .webauthn
            .start_passkey_authentication(&keys)
            .map_err(|_| Error::Passkey)?;
        self.start(
            Ceremony::Login { state, records },
            serde_json::to_value(options.public_key).map_err(|_| Error::Passkey)?,
        )
    }

    pub async fn finish_login(&self, mut credential: Value) -> Result<(), Error> {
        let Ceremony::Login { state, records } = self.take(&credential)? else {
            return Err(Error::Passkey);
        };
        let response: PublicKeyCredential =
            serde_json::from_value(credential["credential"].take()).map_err(|_| Error::Passkey)?;
        check_id(&response.type_, &response.id, &response.raw_id)?;
        if response
            .get_user_unique_id()
            .is_some_and(|id| id != self.admin.as_bytes())
        {
            return Err(Error::Passkey);
        }
        // webauthn-rs 0.6.3 checks crossOrigin during creation only.
        let client: Value = serde_json::from_slice(&response.response.client_data_json)
            .map_err(|_| Error::Passkey)?;
        if client
            .get("crossOrigin")
            .is_some_and(|cross| cross != false)
        {
            return Err(Error::Passkey);
        }
        let result = self
            .webauthn
            .finish_passkey_authentication(&response, &state)
            .map_err(|_| Error::Passkey)?;
        let (id, original) = records
            .iter()
            .find(|(id, _)| id == result.cred_id())
            .ok_or(Error::Passkey)?;
        let mut key: Passkey = serde_json::from_str(original).map_err(|_| Error::Storage)?;
        key.update_credential(&result).ok_or(Error::Passkey)?;
        // Authentication checked the counter at challenge issuance. Compare-and-swap
        // prevents a stale challenge from overwriting a newer counter or a revoked key.
        let changed = sqlx::query(
            "UPDATE admin_passkeys SET credential = ?
                WHERE rp = ? AND id = ? AND credential = ?",
        )
        .bind(serde_json::to_string(&key).map_err(|_| Error::Storage)?)
        .bind(&self.rp)
        .bind(id)
        .bind(original)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() != 1 {
            return Err(Error::Passkey);
        }
        Ok(())
    }
}

fn valid_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn check_id(kind: &str, id: &str, raw: &[u8]) -> Result<(), Error> {
    if kind != "public-key" || !(1..=1023).contains(&raw.len()) || id != URL_SAFE_NO_PAD.encode(raw)
    {
        return Err(Error::Passkey);
    }
    Ok(())
}
