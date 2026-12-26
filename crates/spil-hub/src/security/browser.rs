use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use spil_auth::Tokens;
use spil_protocol::Scope;

use super::{HttpResult, HubSecurity, devices::Lease, internal};
use crate::{AppState, api::devices::*};

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> HttpResult<&'a str> {
    let mut matches = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .filter(|(k, _)| *k == name);
    let (_, value) = matches.next().ok_or(StatusCode::UNAUTHORIZED)?;
    if matches.next().is_some() || value.is_empty() {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(value)
}

impl HubSecurity {
    fn names(&self) -> [&'static str; 2] {
        if self.insecure {
            ["spil_access", "spil_refresh"]
        } else {
            ["__Host-spil_access", "__Host-spil_refresh"]
        }
    }

    fn cookies(&self, pair: Option<Tokens>) -> HttpResult<Response> {
        let mut response = StatusCode::NO_CONTENT.into_response();
        let secure = if self.insecure { "" } else { "; Secure" };
        let [access, refresh] = self.names();
        let cookies = match pair {
            Some(pair) => [
                (access, pair.access, 300),
                (refresh, pair.refresh, 30 * 86400),
            ],
            None => [(access, String::new(), 0), (refresh, String::new(), 0)],
        };
        for (name, value, age) in cookies {
            let value =
                format!("{name}={value}; Path=/; Max-Age={age}; HttpOnly; SameSite=Strict{secure}");
            response
                .headers_mut()
                .append(header::SET_COOKIE, value.parse().map_err(internal)?);
        }
        Ok(response)
    }

    pub(super) async fn issue(&self, options: PairOptions) -> HttpResult<Response> {
        let id = self.devices.enroll(options, None).await?;
        let pair = self.auth.issue(&id).await.map_err(internal)?;
        self.cookies(Some(pair))
    }

    pub(crate) async fn browser(&self, headers: &HeaderMap) -> HttpResult<Lease> {
        let token = cookie(headers, self.names()[0])?;
        let id = self
            .auth
            .access(token)
            .await
            .map_err(|_| StatusCode::UNAUTHORIZED)?;
        self.devices.lease(&id).await
    }

    pub(crate) async fn admin(&self, headers: &HeaderMap) -> HttpResult<String> {
        let device = self.browser(headers).await?.device;
        if !device.scopes.contains(&Scope::Admin) {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(device.id)
    }

    pub(crate) async fn editor(&self, headers: &HeaderMap) -> HttpResult<String> {
        let device = self.browser(headers).await?.device;
        if !device.can_edit() {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(device.id)
    }
}

impl DeviceInfo {
    pub(crate) fn can_edit(&self) -> bool {
        self.scopes.contains(&Scope::Admin)
            || (self.scopes.contains(&Scope::SurfaceEdit)
                && self.profiles.is_empty()
                && self.buttons.is_empty())
    }
}

impl AppState {
    async fn revoke(&self, id: &str) -> HttpResult<StatusCode> {
        let security = self.security()?;
        security.devices.change(id, None).await?;
        if let Some(audio) = &self.audio {
            audio.stop_publisher(id).await;
        }
        security.auth.revoke(id).await.map_err(internal)?;
        Ok(StatusCode::NO_CONTENT)
    }
}

pub(super) async fn session(State(hub): State<AppState>, headers: HeaderMap) -> Json<SessionInfo> {
    let Ok(s) = hub.security() else {
        return Json(SessionInfo::default());
    };
    Json(SessionInfo {
        secured: true,
        insecure: s.insecure,
        passkeys: s.passkeys.is_some(),
        device: s.browser(&headers).await.ok().map(|l| l.device),
        fingerprint: s.fingerprint.clone(),
    })
}

pub(super) async fn login(
    State(hub): State<AppState>,
    Json(input): Json<LoginRequest>,
) -> HttpResult<Response> {
    let s = hub.security()?;
    s.limit("password", 10).await?;
    if !s
        .auth
        .verify_password(input.password.expose())
        .await
        .unwrap_or(false)
    {
        s.devices.record("admin.rejected", "password").await?;
        return Err(StatusCode::UNAUTHORIZED);
    }
    s.issue(PairOptions::admin()).await
}

pub(super) async fn refresh(
    State(hub): State<AppState>,
    headers: HeaderMap,
) -> HttpResult<Response> {
    let s = hub.security()?;
    let token = cookie(&headers, s.names()[1])?;
    let pair = s
        .auth
        .refresh(token)
        .await
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    let id = s
        .auth
        .access(&pair.access)
        .await
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    s.devices.lease(&id).await?;
    s.cookies(Some(pair))
}

pub(super) async fn logout(
    State(hub): State<AppState>,
    headers: HeaderMap,
) -> HttpResult<Response> {
    let s = hub.security()?;
    if let Ok(lease) = s.browser(&headers).await {
        hub.revoke(&lease.device.id).await?;
    } else if let Ok(token) = cookie(&headers, s.names()[1])
        && let Ok(tokens) = s.auth.refresh(token).await
        && let Ok(id) = s.auth.access(&tokens.access).await
    {
        hub.revoke(&id).await?;
    }
    s.cookies(None)
}

pub(super) async fn list(
    State(hub): State<AppState>,
    headers: HeaderMap,
) -> HttpResult<Json<Vec<DeviceInfo>>> {
    let s = hub.security()?;
    s.admin(&headers).await?;
    let mut devices = s.devices.list().await?;
    if let Some(pc) = &hub.pc {
        for device in &mut devices {
            if !device.revoked && device.scopes == [Scope::Agent] {
                device.cache_bytes = pc.cache_bytes(&device.name).await;
            }
        }
    }
    Ok(Json(devices))
}

pub(super) async fn revoke(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<DeviceRevoke>,
) -> HttpResult<StatusCode> {
    let s = hub.security()?;
    s.admin(&headers).await?;
    hub.revoke(&input.id).await
}

pub(super) async fn update(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<DeviceUpdate>,
) -> HttpResult<StatusCode> {
    let s = hub.security()?;
    s.admin(&headers).await?;
    let id = input.id.clone();
    s.devices.change(&id, Some(input)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn register_start(
    State(hub): State<AppState>,
    headers: HeaderMap,
) -> HttpResult<Json<PasskeyStart>> {
    let s = hub.security()?;
    let admin = s.admin(&headers).await?;
    let result = s.keys()?.start_register(&admin).await.map_err(internal)?;
    Ok(Json(serde_json::from_value(result).map_err(internal)?))
}

pub(super) async fn login_start(State(hub): State<AppState>) -> HttpResult<Json<PasskeyStart>> {
    let s = hub.security()?;
    s.limit("passkey", 12).await?;
    let result = s
        .keys()?
        .start_login()
        .await
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    Ok(Json(serde_json::from_value(result).map_err(internal)?))
}

impl PasskeyFinish {
    fn payload(self) -> serde_json::Value {
        json!({"challenge_id":self.challenge_id,"credential":self.credential})
    }
}

pub(super) async fn login_finish(
    State(hub): State<AppState>,
    Json(input): Json<PasskeyFinish>,
) -> HttpResult<Response> {
    let s = hub.security()?;
    s.limit("passkey.finish", 12).await?;
    s.keys()?
        .finish_login(input.payload())
        .await
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    s.issue(PairOptions::admin()).await
}

pub(super) async fn register_finish(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PasskeyFinish>,
) -> HttpResult<StatusCode> {
    let s = hub.security()?;
    let admin = s.admin(&headers).await?;
    s.keys()?
        .finish_register(&admin, input.payload())
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    s.devices.record("passkey.registered", &admin).await?;
    Ok(StatusCode::NO_CONTENT)
}
