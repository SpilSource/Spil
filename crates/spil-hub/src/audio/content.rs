use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};

use axum::{
    Extension, Json,
    body::{Bytes, to_bytes},
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use spil_model::asset::{AssetHash, AssetKind, MediaType};
use tokio::time::{Duration, Instant};

use super::{Audio, library::tone, visible};
use crate::{
    AppState,
    security::{HttpResult, TlsPeer},
};

#[derive(Debug, Default)]
pub(super) struct Cache(VecDeque<Item>);

const SCRUB_INTERVAL: Duration = Duration::from_secs(6 * 3600);

impl AppState {
    /// Run one integrity check at a time, without keeping the server alive.
    pub fn start_asset_scrub(&self) {
        let Some(audio) = self.audio.as_ref().map(Arc::downgrade) else {
            return;
        };
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(SCRUB_INTERVAL).await;
                let Some(audio) = audio.upgrade() else { break };
                let result = tokio::task::spawn_blocking(move || audio.store.scrub()).await;
                match result {
                    Ok(Ok(hashes)) => {
                        for hash in hashes {
                            tracing::error!(%hash,"asset failed integrity check");
                        }
                    }
                    Ok(Err(error)) => tracing::error!(%error, "asset scrub failed"),
                    Err(error) => tracing::error!(%error, "asset scrub worker failed"),
                }
            }
        });
    }
}

#[derive(Debug, Clone)]
struct Item {
    verified: Instant,
    hash: AssetHash,
    size: Option<u32>,
    kind: MediaType,
    bytes: Bytes,
}

impl Cache {
    fn get(&mut self, hash: AssetHash, size: Option<u32>) -> Option<Item> {
        let index = self
            .0
            .iter()
            .position(|i| i.hash == hash && i.size == size)?;
        let hit = self.0.remove(index)?;
        if hit.verified.elapsed() >= SCRUB_INTERVAL {
            return None;
        }
        self.0.push_front(hit.clone());
        Some(hit)
    }

    fn put(&mut self, item: Item) {
        self.0
            .retain(|i| (i.hash, i.size) != (item.hash, item.size));
        self.0.push_front(item);
        let mut bytes = self.0.iter().map(|i| i.bytes.len()).sum::<usize>();
        while bytes > 32 * 1024 * 1024 || self.0.len() > 256 {
            if let Some(old) = self.0.pop_back() {
                bytes -= old.bytes.len()
            } else {
                break;
            }
        }
    }
}

pub(super) async fn upload(
    State(hub): State<AppState>,
    Path(kind): Path<String>,
    request: Request,
) -> HttpResult<Json<AssetHash>> {
    let security = hub.security()?;
    let actor = security.editor(request.headers()).await?;
    let (kind, limit) = match kind.as_str() {
        "icon" => (AssetKind::Icon, 1024 * 1024),
        "sound" => (AssetKind::Sound, 10 * 1024 * 1024),
        _ => return Err(StatusCode::NOT_FOUND),
    };
    security.limit("assets.upload", 60).await?;
    static UPLOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let _slot = UPLOADS
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let bytes = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        to_bytes(request.into_body(), limit),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let hash = hub
        .audio()?
        .work(move |audio| {
            spil_media::validate(kind, &bytes).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
            audio
                .store
                .put(&bytes)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
        })
        .await?;
    security.audit("asset.upload", &actor).await?;
    Ok(Json(hash))
}

async fn agent_assets(hub: &AppState, peer: &TlsPeer) -> HttpResult<BTreeSet<AssetHash>> {
    let lease = hub.security()?.certificate(peer).await?;
    if !hub
        .pc
        .as_ref()
        .is_some_and(|pc| pc.members().contains(&lease.device.name))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let audio = hub.audio()?;
    let state = audio.state.read().await;
    let mut hashes: BTreeSet<_> = state
        .pads
        .iter()
        .map(|p| p.sound)
        .chain([audio.tone])
        .collect();
    if let Some(editor) = &hub.config {
        let revision = editor.active.borrow();
        for (_, call) in revision.config.invocations() {
            let group = call.connector.as_str();
            if (group == "pc"
                || revision
                    .config
                    .machines
                    .values()
                    .any(|g| g.id.as_str() == group && g.members.contains(&lease.device.name)))
                && call.action == "audio.play"
                && let Some(hash) = call
                    .params
                    .get("sound")
                    .and_then(|v| v["asset"].as_str())
                    .and_then(|s| s.parse::<AssetHash>().ok())
            {
                hashes.insert(hash);
            }
        }
    }
    Ok(hashes)
}

pub(super) async fn manifest(
    State(hub): State<AppState>,
    peer: Option<Extension<TlsPeer>>,
) -> HttpResult<Json<BTreeSet<AssetHash>>> {
    let peer = peer.ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Json(agent_assets(&hub, &peer.0).await?))
}

pub(super) async fn original(
    State(hub): State<AppState>,
    peer: Option<Extension<TlsPeer>>,
    headers: HeaderMap,
    Path(hex): Path<String>,
) -> HttpResult<Response> {
    serve(hub, peer, headers, hex, None).await
}

pub(super) async fn thumbnail(
    State(hub): State<AppState>,
    peer: Option<Extension<TlsPeer>>,
    headers: HeaderMap,
    Path((hex, file)): Path<(String, String)>,
) -> HttpResult<Response> {
    let size = file
        .strip_suffix(".png")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|n| (1..=1024).contains(n))
        .ok_or(StatusCode::NOT_FOUND)?;
    serve(hub, peer, headers, hex, Some(size)).await
}

async fn serve(
    hub: AppState,
    peer: Option<Extension<TlsPeer>>,
    headers: HeaderMap,
    hex: String,
    size: Option<u32>,
) -> HttpResult<Response> {
    let hash = format!("sha256:{hex}")
        .parse()
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let security = hub.security()?;
    let audio = hub.audio()?;
    let live = audio.live.lookup(hash).await;
    // Never consult cached data until after the current device and its deck
    // permissions have been checked, including on conditional/range requests.
    if let Some(header) = headers.get(header::AUTHORIZATION) {
        let token = header
            .to_str()
            .ok()
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let device = security.surface(token).await?.device;
        let editor = hub.editor()?;
        if live.is_some() || !editor.grants.allows(&device, &editor.active.borrow(), hash) {
            return Err(StatusCode::FORBIDDEN);
        }
    } else if let Some(Extension(peer)) =
        peer.filter(|p| p.0.fingerprint.is_some() && !headers.contains_key(header::COOKIE))
    {
        if !agent_assets(&hub, &peer).await?.contains(&hash) && live.is_none() {
            return Err(StatusCode::FORBIDDEN);
        }
    } else {
        let device = security.browser(&headers).await?.device;
        if !device.can_edit()
            && !hub.config.as_ref().is_some_and(|editor| {
                let revision = editor.active.borrow();
                editor.grants.allows(&device, &revision, hash)
                    || crate::layout::can_view_icon(&revision.config, &device, hash)
            })
            && !audio.state.read().await.pads.iter().any(|pad| {
                visible(&device, pad)
                    && (pad.sound == hash
                        || pad.icon == Some(hash)
                        || live.as_ref().is_some_and(|(id, _)| *id == pad.id))
            })
        {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let ephemeral = live.is_some();
    let item = match live {
        Some((_, bytes)) if size.is_none() => Item {
            verified: Instant::now(),
            hash,
            size,
            kind: MediaType::Wav,
            bytes,
        },
        Some(_) => return Err(StatusCode::NOT_FOUND),
        None => load(audio, hash, size).await?,
    };
    let tag = match size {
        None => format!("\"{hex}\""),
        Some(n) => format!("\"{hex}-{n}\""),
    };
    let is_audio = AssetKind::Sound.accepts(item.kind);
    let mut response = if headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|v| v == tag.as_str())
    {
        StatusCode::NOT_MODIFIED.into_response()
    } else if is_audio
        && headers.contains_key(header::RANGE)
        && headers
            .get(header::IF_RANGE)
            .is_none_or(|v| v == tag.as_str())
    {
        let len = item.bytes.len();
        let range = headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| range(v, len));
        match range {
            Some((start, end)) => (
                StatusCode::PARTIAL_CONTENT,
                [(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"))],
                item.bytes.slice(start..=end),
            )
                .into_response(),
            None => (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{len}"))],
            )
                .into_response(),
        }
    } else {
        item.bytes.into_response()
    };
    let mime = match item.kind {
        MediaType::Png => "image/png",
        MediaType::Jpeg => "image/jpeg",
        MediaType::Webp => "image/webp",
        MediaType::Gif => "image/gif",
        MediaType::Svg => return Err(StatusCode::NOT_FOUND),
        MediaType::Wav => "audio/wav",
        MediaType::Ogg => "audio/ogg",
        MediaType::Mp3 => "audio/mpeg",
        MediaType::Flac => "audio/flac",
    };
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static(mime),
    );
    h.insert(
        header::ETAG,
        tag.parse().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    );
    h.insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static(if ephemeral {
            "no-store"
        } else {
            "private, max-age=31536000, immutable"
        }),
    );
    h.insert(
        "cross-origin-resource-policy",
        axum::http::HeaderValue::from_static("same-origin"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        axum::http::HeaderValue::from_static("inline"),
    );
    if is_audio {
        h.insert(
            header::ACCEPT_RANGES,
            axum::http::HeaderValue::from_static("bytes"),
        );
    }
    Ok(response)
}

async fn load(audio: &Arc<Audio>, hash: AssetHash, size: Option<u32>) -> HttpResult<Item> {
    if let Some(hit) = audio
        .cache
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .get(hash, size)
    {
        return Ok(hit);
    }
    audio
        .work(move |a| {
            let bytes = if hash == a.tone {
                tone()
            } else {
                a.store.read(hash).map_err(|_| StatusCode::NOT_FOUND)?
            };
            let media = spil_media::sniff(&bytes).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
            let (kind, bytes) = if let Some(size) = size {
                if !AssetKind::Icon.accepts(media) {
                    return Err(StatusCode::NOT_FOUND);
                }
                (
                    MediaType::Png,
                    spil_media::png(&bytes, size).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?,
                )
            } else {
                if media == MediaType::Svg {
                    return Err(StatusCode::NOT_FOUND);
                }
                let kind = if AssetKind::Sound.accepts(media) {
                    AssetKind::Sound
                } else {
                    AssetKind::Image
                };
                spil_media::validate(kind, &bytes).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
                (media, bytes)
            };
            let item = Item {
                verified: Instant::now(),
                hash,
                size,
                kind,
                bytes: bytes.into(),
            };
            a.cache
                .lock()
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .put(item.clone());
            Ok(item)
        })
        .await
}

fn range(header: &str, len: usize) -> Option<(usize, usize)> {
    let (a, b) = header.strip_prefix("bytes=")?.split_once('-')?;
    let last = len.checked_sub(1)?;
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<usize>().ok())
            .flatten()
    };
    if a.is_empty() {
        let suffix = number(b)?;
        return (suffix > 0).then_some((len.saturating_sub(suffix), last));
    }
    let start = number(a)?;
    let end = if b.is_empty() {
        last
    } else {
        number(b)?.min(last)
    };
    (start <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn maintenance_expires_cached_blobs_that_were_corrupted_on_disk() {
        let repo = tempfile::tempdir().unwrap();
        let hub = AppState::open(":memory:")
            .await
            .unwrap()
            .with_assets(repo.path())
            .unwrap();
        let audio = hub.audio().unwrap();
        let mut sound = tone();
        sound[44] = 123;
        let hash = audio.store.put(&sound).unwrap();
        assert_eq!(load(audio, hash, None).await.unwrap().bytes, sound);
        let hex = hash.hex();
        let path = repo
            .path()
            .join("assets/.store/sha256")
            .join(&hex[..2])
            .join(&hex);
        std::fs::write(path, b"tampered").unwrap();
        tokio::time::advance(std::time::Duration::from_secs(6 * 3600 + 1)).await;
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        assert_eq!(
            load(audio, hash, None).await.unwrap_err(),
            StatusCode::NOT_FOUND
        );
    }
}
