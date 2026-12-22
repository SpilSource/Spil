//! The browser selects a pad. Only the hub chooses its hash, gains and target.
mod content;
mod library;
mod live;

use std::{path::Path, sync::Arc};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde_json::json;
use spil_model::asset::AssetKind;
use spil_protocol::{ActionInvoke, ActionPhase, AssetHash, Scope};

use crate::{
    AppState,
    api::{audio::*, devices::DeviceInfo},
    security::HttpResult,
};
pub(crate) use library::Audio;
pub use library::{AudioError, check_directories};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/audio", get(board))
        .route("/api/audio/settings", post(settings))
        .route("/api/audio/pad", post(pad))
        .route("/api/audio/remove", post(remove))
        .route("/api/audio/play", post(play))
        .route("/api/audio/test", post(test))
        .route("/api/audio/live/{id}", get(live::list))
        .route("/api/audio/live/{id}/stop", post(live::stop))
        .route("/api/audio/live/{id}/{sequence}", post(live::publish))
        .route("/api/agent/assets", get(content::manifest))
        .route("/assets/sha256/{hex}", get(content::original))
        .route("/assets/sha256/{hex}/{file}", get(content::thumbnail))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .route(
            "/api/assets/{kind}",
            post(content::upload).layer(DefaultBodyLimit::max(10 * 1024 * 1024)),
        )
}

impl AppState {
    pub fn with_assets(mut self, root: &Path) -> Result<Self, AudioError> {
        if let Some(security) = &self.security {
            check_directories(root, security.dir())?;
        }
        self.audio = Some(Arc::new(Audio::open(root)?));
        Ok(self)
    }

    pub(crate) fn audio(&self) -> HttpResult<&Arc<Audio>> {
        self.audio.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)
    }
}

fn visible(device: &DeviceInfo, pad: &SoundPad) -> bool {
    device.scopes.contains(&Scope::SurfacePress)
        && (device.profiles.is_empty() || device.profiles.iter().any(|id| id == "audio"))
        && (device.buttons.is_empty() || device.buttons.iter().any(|id| id == pad.id.as_str()))
}

async fn board(State(hub): State<AppState>, headers: HeaderMap) -> HttpResult<Json<AudioBoard>> {
    let device = hub.security()?.browser(&headers).await?.device;
    if !device.profiles.is_empty() && !device.profiles.iter().any(|id| id == "audio") {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut board = match &hub.pc {
        Some(pc) => pc.outputs().await.0,
        None => AudioBoard::default(),
    };
    let state = hub.audio()?.state.read().await;
    board.settings = state.settings;
    board.pads = state
        .pads
        .iter()
        .filter(|p| visible(&device, p))
        .cloned()
        .collect();
    Ok(Json(board))
}

async fn settings(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AudioSettings>,
) -> HttpResult<StatusCode> {
    hub.security()?.admin(&headers).await?;
    hub.audio()?
        .edit(move |state| {
            state.settings = input;
            Ok(())
        })
        .await
}

async fn pad(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SoundPad>,
) -> HttpResult<StatusCode> {
    hub.security()?.admin(&headers).await?;
    let audio = hub.audio()?;
    let (sound, icon) = (input.sound, input.icon);
    audio
        .work(move |a| {
            a.validate(sound, AssetKind::Sound)?;
            if let Some(icon) = icon {
                a.validate(icon, AssetKind::Icon)?;
            }
            Ok(())
        })
        .await?;
    audio
        .edit(move |state| {
            match state.pads.iter_mut().find(|p| p.id == input.id) {
                Some(p) => *p = input,
                None => state.pads.push(input),
            }
            Ok(())
        })
        .await
}

async fn remove(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AudioRemove>,
) -> HttpResult<StatusCode> {
    hub.security()?.admin(&headers).await?;
    hub.audio()?
        .edit(move |state| {
            let index = state
                .pads
                .iter()
                .position(|p| p.id == input.id)
                .ok_or(StatusCode::NOT_FOUND)?;
            state.pads.remove(index);
            Ok(())
        })
        .await
}

async fn play(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AudioRemove>,
) -> HttpResult<StatusCode> {
    let security = hub.security()?;
    let lease = security.browser(&headers).await?;
    let state = hub.audio()?.state.read().await;
    let pad = state
        .pads
        .iter()
        .find(|p| p.id == input.id && visible(&lease.device, p))
        .ok_or(StatusCode::NOT_FOUND)?;
    let mut gains = state.settings;
    gains.monitor *= pad.monitor;
    gains.mic *= pad.mic;
    let (sound, route) = (pad.sound, pad.route);
    drop(state);
    if let Some(stream) = hub.audio()?.live.listen(&input.id).await? {
        return stream.play(hub, lease, route, gains).await;
    }
    dispatch(&hub, sound, route, gains, None).await
}

async fn test(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AudioTest>,
) -> HttpResult<StatusCode> {
    hub.security()?.admin(&headers).await?;
    if input.route == AudioRoute::Both {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let audio = hub.audio()?;
    let settings = audio.state.read().await.settings;
    dispatch(&hub, audio.tone, input.route, settings, None).await
}

async fn dispatch(
    hub: &AppState,
    sound: AssetHash,
    route: AudioRoute,
    gains: AudioSettings,
    target: Option<u64>,
) -> HttpResult<StatusCode> {
    let pc = hub.pc.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let (outputs, selection) = pc.outputs().await;
    let machine = outputs.machine.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    if target.is_some_and(|id| id != selection) {
        return Err(StatusCode::CONFLICT);
    }
    if (route != AudioRoute::Mic && !outputs.monitor)
        || (route != AudioRoute::Monitor && !outputs.mic)
    {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    let action = ActionInvoke {
        invocation: uuid::Uuid::new_v4().to_string().into(),
        action: "audio.play".into(),
        params: json!({"sound":{"asset":sound},"route":route,"monitor":gains.monitor,"mic":gains.mic,"duck":gains.duck}),
    };
    match pc.invoke(&machine, selection, action).await? {
        ActionPhase::Done => Ok(StatusCode::NO_CONTENT),
        _ => Err(StatusCode::BAD_GATEWAY),
    }
}
