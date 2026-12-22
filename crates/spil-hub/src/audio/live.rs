//! An admin publishes independently decodable, hash-addressed segments, never a
//! media URL. A slow receiver skips to the oldest segment still in the window.
use std::{collections::VecDeque, sync::Arc, time::Duration};

use axum::{
    Json,
    body::{Bytes, to_bytes},
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
};
use spil_model::{
    asset::{AssetKind, MediaType},
    id::ButtonId,
};
use spil_protocol::AssetHash;
use tokio::{
    sync::{Mutex, OwnedSemaphorePermit, Semaphore, watch},
    time::{Instant, timeout},
};

use super::{dispatch, visible};
use crate::{
    AppState,
    api::audio::{AudioRoute, AudioSegment, AudioSettings},
    security::{HttpResult, Lease},
};

const IDLE: Duration = Duration::from_secs(90);

#[derive(Debug, Default)]
pub(super) struct Live(Mutex<Option<Channel>>);

#[derive(Debug)]
struct Channel {
    pad: ButtonId,
    owner: String,
    updated: Instant,
    segments: VecDeque<(AudioSegment, Bytes)>,
    changed: watch::Sender<()>,
    player: Arc<Semaphore>,
}

impl Channel {
    fn active(&self) -> bool {
        self.updated.elapsed() < IDLE
    }
}

impl super::Audio {
    pub(crate) async fn stop_publisher(&self, owner: &str) {
        let mut current = self.live.0.lock().await;
        if current.as_ref().is_some_and(|c| c.owner == owner) {
            *current = None;
        }
    }

    fn expire_when_idle(self: &Arc<Self>, mut changed: watch::Receiver<()>) {
        let audio = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                match timeout(IDLE, changed.changed()).await {
                    Ok(Ok(())) => continue,
                    Ok(Err(_)) => return,
                    Err(_) => {}
                }
                let Some(audio) = audio.upgrade() else { return };
                let mut current = audio.live.0.lock().await;
                let Some(channel) = current.as_ref() else {
                    return;
                };
                if !changed.same_channel(&channel.changed.subscribe()) {
                    return;
                }
                if !channel.active() {
                    *current = None;
                    return;
                }
            }
        });
    }
}

impl Live {
    pub(super) fn remove_if_missing(&self, library: &super::library::Library) {
        let mut current = self.0.blocking_lock();
        if current
            .as_ref()
            .is_some_and(|c| !library.pads.iter().any(|p| p.id == c.pad))
        {
            *current = None;
        }
    }

    pub(super) async fn lookup(&self, hash: AssetHash) -> Option<(ButtonId, Bytes)> {
        let current = self.0.lock().await;
        let channel = current.as_ref().filter(|c| c.active())?;
        let (_, bytes) = channel.segments.iter().find(|(s, _)| s.sound == hash)?;
        Some((channel.pad.clone(), bytes.clone()))
    }

    pub(super) async fn listen(&self, pad: &ButtonId) -> HttpResult<Option<Listener>> {
        let current = self.0.lock().await;
        let Some(channel) = current.as_ref().filter(|c| &c.pad == pad && c.active()) else {
            return Ok(None);
        };
        let permit = channel
            .player
            .clone()
            .try_acquire_owned()
            .map_err(|_| StatusCode::CONFLICT)?;
        Ok(Some(Listener {
            changed: channel.changed.subscribe(),
            _permit: permit,
            sequence: 0,
        }))
    }
}

pub(super) struct Listener {
    changed: watch::Receiver<()>,
    _permit: OwnedSemaphorePermit,
    sequence: u64,
}

impl Listener {
    async fn next(&mut self, hub: &AppState) -> Option<AssetHash> {
        let audio = hub.audio().ok()?;
        loop {
            self.changed.borrow_and_update();
            {
                let current = audio.live.0.lock().await;
                let channel = current.as_ref().filter(|c| c.active())?;
                if !self.changed.same_channel(&channel.changed.subscribe()) {
                    return None;
                }
                if let Some((segment, _)) = channel
                    .segments
                    .iter()
                    .find(|(s, _)| s.sequence > self.sequence)
                {
                    self.sequence = segment.sequence;
                    return Some(segment.sound);
                }
            }
            timeout(IDLE, self.changed.changed()).await.ok()?.ok()?;
        }
    }

    pub(super) async fn play(
        mut self,
        hub: AppState,
        mut lease: Lease,
        route: AudioRoute,
        gains: AudioSettings,
    ) -> HttpResult<StatusCode> {
        let (_, selection) = hub
            .pc
            .as_ref()
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
            .outputs()
            .await;
        let first = self.next(&hub).await.ok_or(StatusCode::CONFLICT)?;
        // Confirm the first segment synchronously; subsequent segments never
        // follow failover or retry a failed invocation.
        dispatch(&hub, first, route, gains, Some(selection)).await?;
        tokio::spawn(async move {
            tokio::select! {
                biased;
                ()=lease.invalidated()=>{},
                ()=async {
                    while let Some(hash)=self.next(&hub).await{
                        if dispatch(&hub,hash,route,gains,Some(selection)).await.is_err(){break}
                    }
                }=>{}
            }
        });
        Ok(StatusCode::NO_CONTENT)
    }
}

pub(super) async fn list(
    State(hub): State<AppState>,
    Path(id): Path<ButtonId>,
    headers: HeaderMap,
) -> HttpResult<Json<Vec<AudioSegment>>> {
    let device = hub.security()?.browser(&headers).await?.device;
    let audio = hub.audio()?;
    if !audio
        .state
        .read()
        .await
        .pads
        .iter()
        .any(|pad| pad.id == id && visible(&device, pad))
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let current = audio.live.0.lock().await;
    Ok(Json(
        current
            .as_ref()
            .filter(|c| c.pad == id && c.active())
            .into_iter()
            .flat_map(|c| c.segments.iter().map(|(s, _)| *s))
            .collect(),
    ))
}

pub(super) async fn stop(
    State(hub): State<AppState>,
    Path(id): Path<ButtonId>,
    headers: HeaderMap,
) -> HttpResult<StatusCode> {
    hub.security()?.admin(&headers).await?;
    let mut current = hub.audio()?.live.0.lock().await;
    if current.as_ref().is_some_and(|c| c.pad == id) {
        *current = None;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn publish(
    State(hub): State<AppState>,
    Path((id, sequence)): Path<(ButtonId, u64)>,
    request: Request,
) -> HttpResult<StatusCode> {
    let security = hub.security()?;
    let (parts, body) = request.into_parts();
    security.admin(&parts.headers).await?;
    security.limit("audio.live", 120).await?;
    let audio = hub.audio()?;
    if !audio.state.read().await.pads.iter().any(|p| p.id == id) {
        return Err(StatusCode::NOT_FOUND);
    }
    if sequence == 0 || sequence > crate::state::MAX_SEQUENCE {
        return Err(StatusCode::BAD_REQUEST);
    }
    static UPLOAD: Semaphore = Semaphore::const_new(2);
    let _slot = UPLOAD
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let bytes = timeout(Duration::from_secs(15), to_bytes(body, 2 * 1024 * 1024))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let (bytes, sound) = audio
        .work(move |_| {
            if !matches!(
                spil_media::validate(AssetKind::Sound, &bytes),
                Ok(MediaType::Wav)
            ) {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            let sound = spil_assets::hash(&bytes);
            Ok((bytes, sound))
        })
        .await?;
    // The pad may have been removed while the request streamed or decoded.
    // Take locks in the same order as the atomic board writer.
    let library = audio.state.read().await;
    if !library.pads.iter().any(|p| p.id == id) {
        return Err(StatusCode::NOT_FOUND);
    }
    let mut current = audio.live.0.lock().await;
    // Logout and revocation also take this lock. A buffered upload must not
    // resurrect the channel after its publisher has lost access.
    let owner = security.admin(&parts.headers).await?;
    if current.as_ref().is_none_or(|c| !c.active()) {
        if sequence != 1 {
            return Err(StatusCode::CONFLICT);
        }
        security.audit("audio.live", &owner).await?;
        let (changed, receiver) = watch::channel(());
        audio.expire_when_idle(receiver);
        *current = Some(Channel {
            pad: id.clone(),
            owner: owner.clone(),
            updated: Instant::now(),
            segments: VecDeque::new(),
            changed,
            player: Arc::new(Semaphore::new(1)),
        });
    }
    let channel = current.as_mut().ok_or(StatusCode::CONFLICT)?;
    if channel.pad != id
        || channel.owner != owner
        || sequence != channel.segments.back().map_or(1, |(s, _)| s.sequence + 1)
    {
        return Err(StatusCode::CONFLICT);
    }
    if channel.segments.len() == 8 {
        channel.segments.pop_front();
    }
    channel
        .segments
        .push_back((AudioSegment { sound, sequence }, bytes));
    channel.updated = Instant::now();
    channel.changed.send_replace(());
    Ok(StatusCode::NO_CONTENT)
}
