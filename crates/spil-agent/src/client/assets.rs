use std::{
    collections::HashSet,
    io,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use reqwest::{Client, Response, StatusCode, header, redirect};
use spil_agent_core::{MAX_SOUND_BYTES, SoundCache, VerifiedSound};
use spil_protocol::AssetHash;
use tokio::{
    task::spawn_blocking,
    time::{sleep, timeout},
};

use crate::cli::Hub;

const RANGE_BYTES: usize = 256 * 1024;
const CACHE_BYTES: usize = 128 * 1024 * 1024;
const MANIFEST_BYTES: usize = 256 * 1024;

pub(crate) struct Assets {
    pub(crate) attempt: std::path::PathBuf,
    client: Client,
    authority: String,
    cache: Arc<Mutex<SoundCache>>,
}

#[derive(Default)]
struct Download {
    bytes: Vec<u8>,
    no_store: bool,
}

impl Assets {
    pub(super) fn new(hub: &Hub, config: rustls::ClientConfig, dir: &Path) -> Result<Self> {
        let client = Client::builder()
            .tls_backend_preconfigured(config)
            .https_only(true)
            .no_proxy()
            .redirect(redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self {
            attempt: dir.join("update-attempt"),
            client,
            authority: hub.address.clone(),
            cache: Arc::new(Mutex::new(SoundCache::open(dir, CACHE_BYTES)?)),
        })
    }

    pub(super) fn bytes(&self) -> usize {
        self.cache.lock().map_or(0, |cache| cache.bytes())
    }

    pub(crate) fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.client
            .get(format!("https://{}{path}", self.authority))
            .header(header::HOST, &self.authority)
            .header(header::ACCEPT_ENCODING, "identity")
    }

    async fn cached<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut SoundCache) -> io::Result<T> + Send + 'static,
    ) -> Result<T> {
        let cache = self.cache.clone();
        spawn_blocking(move || {
            let mut cache = cache.lock().ok().context("cache unavailable")?;
            Ok(work(&mut cache)?)
        })
        .await?
    }

    pub(super) async fn sync(&self) {
        // Avoid continuously refetching evicted sounds if the profile exceeds the budget.
        let mut synced = HashSet::new();
        loop {
            if let Ok(hashes) = self.manifest().await {
                synced.retain(|hash| hashes.contains(hash));
                for hash in hashes {
                    if synced.contains(&hash) {
                        continue;
                    }
                    let present = self.cached(move |cache| Ok(cache.contains(hash))).await;
                    if matches!(present, Ok(true)) || self.download(hash).await.is_ok() {
                        synced.insert(hash);
                    }
                }
            }
            sleep(Duration::from_secs(30)).await;
        }
    }

    async fn manifest(&self) -> Result<HashSet<AssetHash>> {
        let reply = self.get("/api/agent/assets").send().await?;
        ensure!(reply.status() == StatusCode::OK, "manifest rejected");
        let mut bytes = Vec::new();
        append(reply, &mut bytes, MANIFEST_BYTES).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub(super) async fn sound(&self, hash: AssetHash) -> Result<VerifiedSound> {
        if let Some(sound) = self.cached(move |cache| cache.get(hash)).await? {
            return Ok(sound);
        }
        // Live segments need not appear in the prefetch manifest. The hub
        // authorizes every range against the paired certificate.
        self.download(hash).await
    }

    async fn download(&self, hash: AssetHash) -> Result<VerifiedSound> {
        let Download { bytes, no_store } =
            timeout(Duration::from_secs(30), self.ranges(hash)).await??;
        if no_store {
            return Ok(spawn_blocking(move || VerifiedSound::verify(hash, bytes)).await??);
        }
        self.cached(move |cache| cache.insert(hash, bytes)).await
    }

    async fn ranges(&self, hash: AssetHash) -> Result<Download> {
        let path = format!("/assets/sha256/{}", hash.hex());
        let mut output = Download::default();
        let mut total = None;
        loop {
            let start = output.bytes.len();
            let end = (start + RANGE_BYTES).min(total.unwrap_or(MAX_SOUND_BYTES)) - 1;
            let reply = self
                .get(&path)
                .header(header::RANGE, format!("bytes={start}-{end}"))
                .send()
                .await?;
            ensure!(
                reply.status() == StatusCode::PARTIAL_CONTENT,
                "range rejected"
            );
            let mut ranges = reply.headers().get_all(header::CONTENT_RANGE).iter();
            let range = ranges.next().context("missing content range")?.to_str()?;
            ensure!(ranges.next().is_none(), "multiple content ranges");
            let length = range
                .rsplit_once('/')
                .context("invalid range")?
                .1
                .parse::<usize>()?;
            ensure!(
                (1..=MAX_SOUND_BYTES).contains(&length) && total.is_none_or(|t| t == length),
                "invalid length"
            );
            let last = end.min(length - 1);
            ensure!(
                range == format!("bytes {start}-{last}/{length}"),
                "invalid range"
            );
            output.no_store |= reply
                .headers()
                .get_all(header::CACHE_CONTROL)
                .iter()
                .any(|value| {
                    value.to_str().map_or(true, |v| {
                        v.split(',')
                            .any(|directive| directive.trim().eq_ignore_ascii_case("no-store"))
                    })
                });
            append(reply, &mut output.bytes, last + 1).await?;
            ensure!(output.bytes.len() == last + 1, "incomplete range");
            if output.bytes.len() == length {
                return Ok(output);
            }
            total = Some(length);
        }
    }
}

async fn append(mut reply: Response, bytes: &mut Vec<u8>, limit: usize) -> Result<()> {
    ensure!(
        reply
            .content_length()
            .is_none_or(|len| len <= (limit - bytes.len()) as u64),
        "oversized body"
    );
    while let Some(chunk) = reply.chunk().await? {
        ensure!(chunk.len() <= limit - bytes.len(), "oversized body");
        bytes.extend_from_slice(&chunk);
    }
    Ok(())
}
