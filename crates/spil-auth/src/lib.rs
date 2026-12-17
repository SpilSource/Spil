//! Browser sessions and local administrator authentication.

use std::{fmt, net::Ipv4Addr, path::Path, sync::Arc, time::Duration};

use argon2::PasswordHash;
use session_guard::{
    Check, Checks, ClientContext, Guard, GuardConfig, IssuedToken, Outcome, RotationConfig,
    SessionToken, TokenHash,
};
use spil_protocol::SecretString;
use sqlx::SqlitePool;
use time::OffsetDateTime;

use crate::store::{Store, micros};

mod password;
mod store;

const LIFETIME: Duration = Duration::from_secs(30 * 86400);
const ACCESS_LIFETIME: Duration = Duration::from_secs(300);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("first run requires SPIL_ADMIN_PASSWORD with at least 12 characters")]
    InitialPassword,
    #[error("invalid or expired session")]
    InvalidToken,
    #[error("too many administrator password attempts")]
    RateLimited,
    #[error("cannot read or create auth.key: {0}")]
    Key(#[from] std::io::Error),
    #[error("auth.key must be accessible only to its owner")]
    KeyPermissions,
    #[error("cannot create or open the administrator password verifier with auth.key")]
    InvalidVerifier,
    #[error("authentication database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("session configuration error: {0}")]
    Configuration(#[from] session_guard::ConfigError),
    #[error("session error: {0}")]
    Session(#[from] session_guard::GuardError),
    #[error("secure randomness unavailable")]
    Random(#[from] getrandom::Error),
    #[error("password worker failed")]
    Worker(#[from] tokio::task::JoinError),
}

pub struct Tokens {
    pub access: String,
    pub refresh: String,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tokens([redacted])")
    }
}

#[derive(Clone)]
pub struct Auth {
    pool: SqlitePool,
    verifier: Arc<PasswordHash>,
    guard: Guard<Store, String>,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Auth").finish_non_exhaustive()
    }
}

fn context() -> ClientContext {
    // LAN addresses and inferred geolocation are not identity signals.
    ClientContext::new(Ipv4Addr::UNSPECIFIED.into())
}

impl Auth {
    /// Only a new database consumes `initial_password`. Keep `dir/auth.key` with its backups.
    pub async fn open(
        pool: SqlitePool,
        dir: &Path,
        initial_password: Option<SecretString>,
    ) -> Result<Self, Error> {
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&pool)
            .await?;
        let verifier = password::open(&pool, dir, initial_password).await?;
        let config = GuardConfig::builder()
            .session_lifetime(LIFETIME)
            .idle_timeout(LIFETIME)
            // Only refresh requests reach the guard. Rotate on every presentation, and
            // treat reuse even before the successor is presented as grounds for revocation.
            .rotation(RotationConfig {
                interval: Duration::from_nanos(1),
                grace: Duration::ZERO,
                reuse_detection: LIFETIME,
            })
            .checks(Checks::none().weight(Check::OrphanedToken, 100))
            .build()?;
        let guard = Guard::builder(Store(pool.clone()), config)
            .subject::<String>()
            .build();
        guard.purge_expired().await?;
        Ok(Self {
            pool,
            verifier,
            guard,
        })
    }

    /// Five failed or outstanding attempts per minute across all clients.
    pub async fn verify_password(&self, password: &str) -> Result<bool, Error> {
        password::verify(&self.pool, self.verifier.clone(), password).await
    }

    /// Start a session for a device already authenticated by the caller.
    pub async fn issue(&self, device: &str) -> Result<Tokens, Error> {
        self.guard.purge_expired().await?;
        let session = self
            .guard
            .login(&device.to_owned(), &context(), None)
            .await?;
        self.tokens(session.token).await
    }

    /// Replace both tokens. Concurrent use of the same refresh token revokes the family.
    pub async fn refresh(&self, refresh: &str) -> Result<Tokens, Error> {
        let Outcome::Authenticated(auth) = self.guard.authenticate(refresh, &context()).await?
        else {
            return Err(Error::InvalidToken);
        };
        let Some(next) = auth.rotated else {
            // A second request can read the current token before the first rotation commits.
            self.guard
                .revoke_session(&auth.session.subject, auth.session.session_id, &context())
                .await?;
            return Err(Error::InvalidToken);
        };
        self.tokens(next).await
    }

    async fn tokens(&self, refresh: IssuedToken) -> Result<Tokens, Error> {
        let access = SessionToken::generate()?;
        // Never recreate a session that was revoked while the guard was returning.
        let updated = sqlx::query(
            "UPDATE auth_tokens SET access_hash = ? WHERE hash = ? AND superseded_at IS NULL
             AND session_id IN (SELECT id FROM auth_sessions WHERE expires_at > ?)",
        )
        .bind(access.hash().as_bytes().as_slice())
        .bind(TokenHash::of(refresh.expose()).as_bytes().as_slice())
        .bind(micros(OffsetDateTime::now_utc()))
        .execute(&self.pool)
        .await?;
        if updated.rows_affected() != 1 {
            return Err(Error::InvalidToken);
        }
        Ok(Tokens {
            access: access.expose().to_owned(),
            refresh: refresh.expose().to_owned(),
        })
    }

    /// Return the device ID. The caller checks current device status and scopes.
    pub async fn access(&self, access: &str) -> Result<String, Error> {
        let hash = TokenHash::from_presented(access).ok_or(Error::InvalidToken)?;
        let now = OffsetDateTime::now_utc();
        let subject: String = sqlx::query_scalar(
            "SELECT s.subject FROM auth_sessions s JOIN auth_tokens t ON s.id = t.session_id
             WHERE t.access_hash = ? AND t.superseded_at IS NULL AND s.step_up_required = 0
             AND s.expires_at > ? AND t.issued_at > ?",
        )
        .bind(hash.as_bytes().as_slice())
        .bind(micros(now))
        .bind(micros(now - ACCESS_LIFETIME))
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::InvalidToken)?;
        serde_json::from_str(&subject).map_err(|_| Error::InvalidToken)
    }

    /// Invalidate every existing session for this device.
    pub async fn revoke(&self, device: &str) -> Result<(), Error> {
        self.guard
            .revoke_all_for_subject(&device.to_owned(), &context())
            .await?;
        Ok(())
    }
}
