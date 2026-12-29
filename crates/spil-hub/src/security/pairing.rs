use std::time::{Duration, Instant};

use axum::extract::{
    State,
    ws::{Message, WebSocket, WebSocketUpgrade},
};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD, Engine};
use qrcode::{QrCode, render::svg};
use serde::{Serialize, de::DeserializeOwned};
use spil_protocol::{Scope, SecretString};
use subtle::ConstantTimeEq;
use tokio::time::timeout;
use uuid::Uuid;

use super::{HttpResult, HubSecurity, TlsPeer, devices::now, internal};
use crate::{
    AppState,
    api::devices::{BrowserPair, PairOptions, PairWindow, SurfaceTokenInfo},
};

pub(super) async fn surface_token(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(options): Json<PairOptions>,
) -> HttpResult<Json<SurfaceTokenInfo>> {
    let security = hub.security()?;
    if security.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    security.admin(&headers).await?;
    options.validate(&[])?;
    if options.scopes != [Scope::SurfacePress] {
        return Err(StatusCode::BAD_REQUEST);
    }
    security.limit("surface.issue", 12).await?;
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(internal)?;
    let token = SecretString::new(BASE64_URL_SAFE_NO_PAD.encode(bytes));
    let digest = spil_pki::fingerprint(token.expose().as_bytes());
    let id = security
        .devices
        .register(options, None, Some(digest))
        .await?;
    Ok(Json(SurfaceTokenInfo {
        id,
        token,
        fingerprint: security.fingerprint.clone(),
    }))
}

impl HubSecurity {
    pub(crate) async fn surface(&self, token: &str) -> HttpResult<super::Lease> {
        if self.insecure {
            return Err(StatusCode::FORBIDDEN);
        }
        self.devices.surface_token(token).await
    }
}

const WINDOW: Duration = Duration::from_secs(180);

#[derive(Clone)]
pub(super) struct Pending {
    id: Uuid,
    deadline: Instant,
    secret: SecretString,
    attempts: u8,
    options: PairOptions,
}

fn pin() -> HttpResult<String> {
    // Sample uniformly, including codes with leading zeros.
    loop {
        let value = getrandom::u32().map_err(internal)?;
        if value < 4_294_000_000 {
            return Ok(format!("{:06}", value % 1_000_000));
        }
    }
}

pub(super) async fn open(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(options): Json<PairOptions>,
) -> HttpResult<Json<PairWindow>> {
    let security = hub.security()?;
    let admin = security.admin(&headers).await?;
    options.validate(hub.pc.as_ref().map_or(&[], |pc| pc.members()))?;
    security.limit("pair.open", 12).await?;
    let mut result = PairWindow {
        expires_at: now() + WINDOW.as_secs() as i64,
        pin: None,
        url: None,
        qr: None,
    };
    let secret = if options.scopes == [Scope::Agent] {
        if security.insecure {
            return Err(StatusCode::FORBIDDEN);
        }
        let pin = SecretString::new(pin()?);
        result.pin = Some(pin.clone());
        pin
    } else {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(internal)?;
        let token = BASE64_URL_SAFE_NO_PAD.encode(bytes);
        let link = format!(
            "{}/#pair={token}&fingerprint={}",
            security.origin, security.fingerprint
        );
        let image = QrCode::new(link.as_bytes())
            .map_err(internal)?
            .render::<svg::Color>()
            .min_dimensions(360, 360)
            .build();
        result.qr = Some(SecretString::new(format!(
            "data:image/svg+xml;base64,{}",
            BASE64_STANDARD.encode(image)
        )));
        result.url = Some(SecretString::new(link));
        SecretString::new(token)
    };
    security.devices.record("pair.open", &admin).await?;
    *security.pending.lock().await = Some(Pending {
        id: Uuid::new_v4(),
        deadline: Instant::now() + WINDOW,
        secret,
        attempts: 5,
        options,
    });
    Ok(Json(result))
}

impl HubSecurity {
    async fn attempt(&self, agent: bool) -> HttpResult<Pending> {
        let mut slot = self.pending.lock().await;
        let pending = slot
            .as_mut()
            .filter(|p| {
                p.deadline > Instant::now() && (p.options.scopes == [Scope::Agent]) == agent
            })
            .ok_or(StatusCode::UNAUTHORIZED)?;
        pending.attempts = pending
            .attempts
            .checked_sub(1)
            .ok_or(StatusCode::TOO_MANY_REQUESTS)?;
        Ok(pending.clone())
    }

    // Re-check the active window after the handshake. Only one concurrent
    // attempt can consume it, even if the administrator opened a new window.
    async fn consume(&self, id: Uuid) -> HttpResult<PairOptions> {
        self.pending
            .lock()
            .await
            .take_if(|p| p.id == id && p.deadline > Instant::now())
            .map(|p| p.options)
            .ok_or(StatusCode::UNAUTHORIZED)
    }
}

pub(super) async fn browser(
    State(hub): State<AppState>,
    Json(input): Json<BrowserPair>,
) -> HttpResult<Response> {
    let security = hub.security()?;
    let pending = security.attempt(false).await?;
    if input.fingerprint != security.fingerprint
        || !bool::from(
            pending
                .secret
                .expose()
                .as_bytes()
                .ct_eq(input.token.expose().as_bytes()),
        )
    {
        security.devices.record("pair.rejected", "browser").await?;
        return Err(StatusCode::UNAUTHORIZED);
    }
    security.issue(security.consume(pending.id).await?).await
}

pub(super) async fn agent(
    State(hub): State<AppState>,
    headers: HeaderMap,
    peer: Option<Extension<TlsPeer>>,
    upgrade: WebSocketUpgrade,
) -> HttpResult<Response> {
    let security = hub.security()?.clone();
    if headers.contains_key(header::ORIGIN) || security.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    let Extension(peer) = peer.ok_or(StatusCode::FORBIDDEN)?;
    let pending = security.attempt(true).await?;
    Ok(upgrade
        .max_frame_size(32768)
        .max_message_size(32768)
        .on_upgrade(move |mut ws| async move {
            if !matches!(
                timeout(
                    Duration::from_secs(15),
                    exchange(&mut ws, &security, pending, &peer)
                )
                .await,
                Ok(Some(()))
            ) {
                let _ = security.devices.record("pair.rejected", "agent").await;
            }
        })
        .into_response())
}

async fn receive<T: DeserializeOwned>(ws: &mut WebSocket) -> Option<T> {
    let Message::Text(text) = ws.recv().await?.ok()? else {
        return None;
    };
    serde_json::from_str(&text).ok()
}

async fn send(ws: &mut WebSocket, data: &impl Serialize) -> Option<()> {
    ws.send(Message::Text(serde_json::to_string(data).ok()?.into()))
        .await
        .ok()
}

async fn exchange(
    ws: &mut WebSocket,
    security: &HubSecurity,
    pending: Pending,
    peer: &TlsPeer,
) -> Option<()> {
    let offer = receive(ws).await?;
    let (server, challenge) = spil_pair::Server::start(
        pending.secret.expose(),
        &pending.options.name,
        &security.fingerprint,
        &peer.exporter,
        offer,
    )
    .ok()?;
    send(ws, &challenge).await?;
    let verified = server.verify(receive(ws).await?).ok()?;
    let options = security.consume(pending.id).await.ok()?;
    let cert = security
        .identity
        .issue(&options.name, verified.csr())
        .ok()?;
    let fingerprint = spil_pki::fingerprint(&cert);
    let grant = verified.issue(cert).ok()?;
    security
        .devices
        .enroll(options, Some(fingerprint))
        .await
        .ok()?;
    send(ws, &grant).await
}
