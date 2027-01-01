mod browser;
mod devices;
mod mcp;
#[cfg(test)]
mod mcp_tests;
mod pairing;
mod profile;
mod transport;
pub(crate) mod updates;

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use spil_auth::Auth;
use spil_pki::HubIdentity;
use spil_protocol::SecretString;
use spil_vault::{Passkeys, Vault};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::Mutex;
use url::Url;

use crate::AppState;
use devices::Devices;
pub(crate) use devices::Lease;
pub(crate) use transport::TlsPeer;

pub(crate) type HttpResult<T> = Result<T, StatusCode>;

fn internal<T>(_: T) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}

#[derive(Debug, thiserror::Error)]
pub enum SecurityError {
    #[error(
        "expected an absolute HTTPS origin without path, credentials or query, or HTTP with --allow-http"
    )]
    Origin,
    #[error("could not initialize private hub credentials: {0}")]
    Directory(#[from] std::io::Error),
    #[error("security database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("could not open hub identity or TLS certificate")]
    Identity,
    #[error(
        "could not initialize admin sessions; set SPIL_ADMIN_PASSWORD (at least 12 characters) on first run"
    )]
    Auth,
    #[error("could not initialize passkeys for this origin")]
    Passkeys,
    #[error("could not open encrypted secret store")]
    Vault,
}

pub struct HubSecurity {
    directory: std::path::PathBuf,
    origin: String,
    authority: String,
    pub(crate) insecure: bool,
    fingerprint: String,
    identity: HubIdentity,
    auth: Auth,
    devices: Devices,
    vault: Vault,
    passkeys: Option<Passkeys>,
    pending: Mutex<Option<pairing::Pending>>,
    limits: Mutex<HashMap<&'static str, VecDeque<Instant>>>,
}

impl std::fmt::Debug for HubSecurity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubSecurity")
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl HubSecurity {
    pub async fn open(
        dir: &Path,
        origin: &str,
        insecure: bool,
        external: Option<(&Path, &Path)>,
        password: Option<SecretString>,
    ) -> Result<Self, SecurityError> {
        let url = Url::parse(origin).map_err(|_| SecurityError::Origin)?;
        let scheme = if insecure { "http" } else { "https" };
        if url.scheme() != scheme
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || (insecure && external.is_some())
        {
            return Err(SecurityError::Origin);
        }
        let origin = url.origin().ascii_serialization();
        let authority = url[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
        let host = url.host().ok_or(SecurityError::Origin)?.to_string();
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.recursive(true).create(dir)?;
        let identity = HubIdentity::open(dir, &[host.trim_matches(['[', ']']).into()], external)
            .map_err(|_| SecurityError::Identity)?;
        let fingerprint = identity.fingerprint();
        let db = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(dir.join("devices.db"))
                    .create_if_missing(true),
            )
            .await?;
        let auth = Auth::open(db.clone(), dir, password)
            .await
            .map_err(|_| SecurityError::Auth)?;
        let devices = Devices::open(db.clone()).await?;
        let vault = Vault::open(db.clone(), dir)
            .await
            .map_err(|_| SecurityError::Vault)?;
        let passkeys = if !insecure && url.domain().is_some_and(|d| d.contains('.')) {
            Some(
                Passkeys::open(db, &origin)
                    .await
                    .map_err(|_| SecurityError::Passkeys)?,
            )
        } else {
            None
        };
        Ok(Self {
            directory: dir.to_owned(),
            origin,
            authority,
            insecure,
            identity,
            fingerprint,
            auth,
            devices,
            vault,
            passkeys,
            pending: Mutex::default(),
            limits: Mutex::default(),
        })
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.directory
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub(crate) async fn audit(&self, event: &str, device: &str) -> HttpResult<()> {
        self.devices.record(event, device).await
    }

    fn keys(&self) -> HttpResult<&Passkeys> {
        self.passkeys.as_ref().ok_or(StatusCode::FORBIDDEN)
    }

    pub(crate) async fn limit(&self, name: &'static str, max: usize) -> HttpResult<()> {
        let mut limits = self.limits.lock().await;
        let attempts = limits.entry(name).or_default();
        let now = Instant::now();
        while attempts
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
        {
            attempts.pop_front();
        }
        if attempts.len() >= max {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        attempts.push_back(now);
        Ok(())
    }

    pub(crate) async fn certificate(&self, peer: &TlsPeer) -> HttpResult<Lease> {
        self.devices
            .certificate(
                peer.fingerprint
                    .as_deref()
                    .ok_or(StatusCode::UNAUTHORIZED)?,
            )
            .await
    }

    pub(crate) async fn seen(&self, id: &str, version: &str, latency: Duration) -> HttpResult<()> {
        self.devices
            .seen(id, version, latency.as_millis().try_into().ok())
            .await
    }

    fn allowed(&self, request: &Request) -> bool {
        let headers = request.headers();
        if !self.insecure && request.extensions().get::<TlsPeer>().is_none() {
            return false;
        }
        let path = request.uri().path();
        if path == "/api/agent/press" {
            return *request.method() == Method::POST
                && !self.insecure
                && request
                    .extensions()
                    .get::<TlsPeer>()
                    .is_some_and(|p| p.fingerprint.is_some())
                && !headers.contains_key(header::COOKIE)
                && !headers.contains_key(header::ORIGIN);
        }
        if path.starts_with("/assets/sha256/") && headers.contains_key(header::AUTHORIZATION) {
            return matches!(*request.method(), Method::GET | Method::HEAD)
                && !self.insecure
                && !headers.contains_key(header::COOKIE)
                && !headers.contains_key(header::ORIGIN);
        }
        // Pinned agent traffic may use the discovered IP rather than the
        // browser origin. Only enable the exception for actual mTLS clients.
        if matches!(path, "/api/agent/update" | "/api/agent/update/download") {
            return *request.method() == Method::GET
                && !self.insecure
                && request
                    .extensions()
                    .get::<TlsPeer>()
                    .is_some_and(|p| p.fingerprint.is_some())
                && !headers.contains_key(header::COOKIE)
                && !headers.contains_key(header::ORIGIN)
                && !headers.contains_key(header::AUTHORIZATION);
        }
        if (path == "/api/agent/assets" || path.starts_with("/assets/sha256/"))
            && !self.insecure
            && request
                .extensions()
                .get::<TlsPeer>()
                .is_some_and(|p| p.fingerprint.is_some())
            && !headers.contains_key(header::COOKIE)
        {
            return matches!(*request.method(), Method::GET | Method::HEAD)
                && !headers.contains_key(header::ORIGIN);
        }
        if matches!(path, "/agent" | "/pair" | "/connector" | "/surface") {
            return !self.insecure && !headers.contains_key(header::ORIGIN);
        }
        if path == "/mcp" {
            // HTTP/2 may supply only :authority. If both forms are present,
            // neither may disagree with the configured HTTPS origin.
            let mut hosts = headers.get_all(header::HOST).iter();
            let host = hosts.next();
            let authority = request.uri().authority();
            return *request.method() == Method::POST
                && self.mcp_transport(headers)
                && (host.is_some() || authority.is_some())
                && hosts.next().is_none()
                && host.is_none_or(|v| v.as_bytes() == self.authority.as_bytes())
                && authority.is_none_or(|a| a.as_str() == self.authority)
                && request.uri().scheme_str().is_none_or(|s| s == "https");
        }
        let authority = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .or_else(|| request.uri().authority().map(|a| a.as_str()));
        if authority != Some(self.authority.as_str()) {
            return false;
        }
        let mut origins = headers.get_all(header::ORIGIN).iter();
        let origin = origins.next();
        if origins.next().is_some()
            || origin.is_some_and(|v| v.as_bytes() != self.origin.as_bytes())
        {
            return false;
        }
        if path == "/ws" && origin.is_none() {
            return false;
        }
        matches!(*request.method(), Method::GET | Method::HEAD)
            || (origin.is_some() && headers.get("x-spil-csrf").is_some_and(|v| v == "1"))
    }
}

impl AppState {
    pub(crate) fn security(&self) -> HttpResult<&Arc<HubSecurity>> {
        self.security.as_ref().ok_or(StatusCode::FORBIDDEN)
    }

    pub fn with_security(mut self, security: Arc<HubSecurity>) -> Self {
        self.security = Some(security);
        self
    }

    pub fn hub_id(&self) -> &str {
        &self.hub_id
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/session", get(browser::session))
        .route("/api/login", post(browser::login))
        .route("/api/logout", post(browser::logout))
        .route("/api/refresh", post(browser::refresh))
        .route("/api/devices", get(browser::list))
        .route("/api/surfaces/token", post(pairing::surface_token))
        .route("/api/mcp/token", post(mcp::issue))
        .route("/api/agent/press", post(crate::layout::shortcut))
        .route("/surface", get(crate::session::external))
        .route("/api/devices/revoke", post(browser::revoke))
        .route("/api/devices/update", post(browser::update))
        .route("/api/pair/open", post(pairing::open))
        .route("/api/pair/browser", post(pairing::browser))
        .route(
            "/api/passkeys/register/start",
            post(browser::register_start),
        )
        .route(
            "/api/passkeys/register/finish",
            post(browser::register_finish),
        )
        .route("/api/passkeys/login/start", post(browser::login_start))
        .route("/api/passkeys/login/finish", post(browser::login_finish))
        .route("/api/ca.der", get(ca))
        .route("/api/ca.mobileconfig", get(profile::download))
        .route("/api/ca-qr.svg", get(profile::qr))
        .route("/pair", get(pairing::agent))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .merge(updates::routes())
}

async fn ca(State(hub): State<AppState>) -> HttpResult<Response> {
    let s = hub.security()?;
    if s.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-x509-ca-cert"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=spil-ca.cer",
            ),
        ],
        s.identity.ca_der(),
    )
        .into_response())
}

pub(crate) async fn guard(State(hub): State<AppState>, request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/api/") || request.uri().path() == "/mcp";
    let media = request.uri().path().starts_with("/assets/sha256/");
    let allowed = match &hub.security {
        Some(s) => s.allowed(&request),
        None => matches!(*request.method(), Method::GET | Method::HEAD),
    };
    let mut response = if allowed {
        next.run(request).await
    } else {
        StatusCode::FORBIDDEN.into_response()
    };
    let h = response.headers_mut();
    if api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    let csp = if media {
        "default-src 'none'; sandbox"
    } else {
        "default-src 'self'; script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; img-src 'self' data:; media-src 'self'; style-src 'self' 'unsafe-inline'"
    };
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    response
}
