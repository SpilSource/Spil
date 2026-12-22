use std::collections::BTreeMap;
use std::io::ErrorKind;

use spil_assets::{Store, hash};
use spil_fetch::Fetcher;
use spil_model::asset::{AssetHash, AssetKind, AssetLockEntry, AssetRef, AssetUrl};

use crate::{Audit, Error, Mode, Outcome, Report, Request, ResolvedAsset, audit};

pub fn byte_limit(kind: AssetKind) -> usize {
    match kind {
        AssetKind::Icon => 1024 * 1024,
        AssetKind::Image => 8 * 1024 * 1024,
        AssetKind::Sound => 10 * 1024 * 1024,
    }
}

/// Offline inspection. Missing sources are reported as `NeedsResolve`;
/// integrity failures are returned as `Error::Rejected` with the full diff.
pub async fn plan(store: &Store, requests: &[Request]) -> Result<Vec<Report>, Error> {
    batch(
        store,
        requests,
        Mode::Plan,
        None::<&Fetcher>,
        &mut Vec::new(),
        None,
    )
    .await
}

/// Returns one report per distinct source, in first-use order. Only pass a
/// fetcher when the actor has authorized network access. The fetcher's policy
/// must come from the trusted hub settings, never from the input checkout.
pub async fn resolve(
    store: &Store,
    requests: &[Request],
    mode: Mode,
    fetcher: Option<&Fetcher>,
    audit: &mut Audit,
    actor: &str,
) -> Result<Vec<Report>, Error> {
    resolve_reviewed(store, requests, mode, fetcher, audit, actor, None).await
}

/// Like [`resolve`], but require the proposed bytes of a single source to
/// match the reviewed hash. This does not replace any authored pins.
pub async fn resolve_reviewed(
    store: &Store,
    requests: &[Request],
    mode: Mode,
    fetcher: Option<&Fetcher>,
    audit: &mut Audit,
    actor: &str,
    expected: Option<AssetHash>,
) -> Result<Vec<Report>, Error> {
    batch(
        store,
        requests,
        mode,
        fetcher,
        &mut (audit, actor),
        expected,
    )
    .await
}

trait Journal {
    async fn record(&mut self, mode: Mode, report: &Report) -> Result<(), Error>;
}

impl Journal for (&mut Audit, &str) {
    async fn record(&mut self, mode: Mode, report: &Report) -> Result<(), Error> {
        self.0.append(self.1, mode, report).await
    }
}

impl Journal for Vec<Report> {
    async fn record(&mut self, _: Mode, report: &Report) -> Result<(), Error> {
        self.push(report.clone());
        Ok(())
    }
}

struct Reply {
    body: Result<Option<Vec<u8>>, String>,
    etag: Option<String>,
    trace: Vec<String>,
}

trait Remote {
    async fn get(&self, url: &AssetUrl, limit: usize, etag: Option<&str>) -> Reply;
}

impl Remote for Fetcher {
    async fn get(&self, url: &AssetUrl, limit: usize, etag: Option<&str>) -> Reply {
        match self.fetch(url, limit, etag).await {
            Ok(download) => Reply {
                body: Ok(download.bytes),
                etag: download.etag,
                trace: download.trace,
            },
            Err(error) => Reply {
                body: Err(error.to_string()),
                etag: None,
                trace: error.trace().to_vec(),
            },
        }
    }
}

struct Consumer<'a> {
    source: &'a AssetRef,
    kind: AssetKind,
    pin: Option<AssetHash>,
    conflict: Option<&'static str>,
}

// Merge before downloading: an unpinned reference must not weaken another
// consumer's pin, and an image also used as an icon must meet the icon caps.
fn consumers(requests: &[Request]) -> Vec<Consumer<'_>> {
    let mut groups = Vec::<Consumer>::new();
    let mut indices = BTreeMap::new();
    for Request { source, kind } in requests {
        let key = match source {
            AssetRef::Hash { asset } => (None, Some(*asset)),
            _ => (source.source_key(), None),
        };
        let index = *indices.entry(key).or_insert_with(|| {
            groups.push(Consumer {
                source,
                kind: *kind,
                pin: None,
                conflict: None,
            });
            groups.len() - 1
        });
        let group = &mut groups[index];
        if (group.kind == AssetKind::Sound) != (*kind == AssetKind::Sound) {
            group.conflict = Some("conflicting sound and visual kinds");
        } else if *kind == AssetKind::Icon {
            group.kind = *kind;
        }
        if let Some(&pin) = source.pin()
            && group.pin.replace(pin).is_some_and(|old| old != pin)
        {
            group.conflict = Some("conflicting sha256 pins");
        }
    }
    groups
}

async fn batch(
    store: &Store,
    requests: &[Request],
    mode: Mode,
    remote: Option<&impl Remote>,
    journal: &mut impl Journal,
    expected: Option<AssetHash>,
) -> Result<Vec<Report>, Error> {
    let groups = consumers(requests);
    if expected.is_some() && groups.len() != 1 {
        return Err(Error::Conflict);
    }
    let original = store.load_lock()?;
    let mut lock = original.clone();
    let mut reports = Vec::new();
    for consumer in groups {
        let key = consumer.source.source_key();
        let old = key.as_ref().and_then(|key| original.entries.get(key));
        let mut report = Report {
            source: match consumer.source {
                AssetRef::Hash { asset } => asset.to_string(),
                AssetRef::Path { path, .. } => format!("path:{path}"),
                AssetRef::Url { url, .. } => format!(
                    "url:{}",
                    url.as_str()
                        .split_once('?')
                        .map_or(url.as_str(), |(base, _)| base)
                ),
            },
            host: consumer.source.remote_host().map(str::to_owned),
            kind: consumer.kind,
            before: old.map(ResolvedAsset::from),
            after: None,
            outcome: Outcome::NeedsResolve,
            trace: Vec::new(),
            reason: None,
        };
        match consumer
            .process(store, mode, old, remote, journal, &mut report)
            .await
        {
            Ok(entry) => {
                if expected.is_some() && report.after.map(|a| a.hash) != expected {
                    report.outcome = Outcome::Failed;
                    report.reason = Some(Error::Conflict.to_string());
                    if mode != Mode::Plan {
                        journal.record(mode, &report).await?;
                    }
                    return Err(Error::Conflict);
                }
                if let (Some(key), Some((entry, bytes))) = (key, entry) {
                    if let Some(bytes) = bytes
                        && let Err(error) = store.put(&bytes)
                    {
                        report.outcome = Outcome::Failed;
                        report.reason = Some(error.to_string());
                    } else {
                        lock.entries.insert(key, entry);
                    }
                }
            }
            Err(Failure::Audit(error)) => return Err(error),
            Err(error) => {
                if report.outcome != Outcome::Stale {
                    report.outcome = Outcome::Failed;
                }
                report.reason = Some(error.to_string());
            }
        }
        if mode != Mode::Plan {
            journal.record(mode, &report).await?;
        }
        reports.push(report);
    }
    if reports.iter().any(|r| r.reason.is_some()) {
        return Err(Error::Rejected(reports));
    }
    if lock != original {
        if store.load_lock()? != original {
            return Err(Error::Conflict);
        }
        store.save_lock(&lock)?;
    }
    Ok(reports)
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("sha256 pin mismatch: expected {0}, got {1}")]
    Pin(AssetHash, AssetHash),
    #[error(transparent)]
    Store(#[from] spil_assets::Error),
    #[error("media validation: {0}")]
    Media(#[from] spil_media::Error),
    #[error("media worker: {0}")]
    Worker(#[from] tokio::task::JoinError),
    #[error("fetch: {0}")]
    Fetch(String),
    #[error(transparent)]
    Audit(Error),
}

impl Consumer<'_> {
    fn check_pin(&self, hash: AssetHash) -> Result<(), Failure> {
        if let Some(pin) = self.pin
            && pin != hash
        {
            return Err(Failure::Pin(pin, hash));
        }
        Ok(())
    }

    async fn inspect(&self, bytes: Vec<u8>) -> Result<(ResolvedAsset, Vec<u8>), Failure> {
        let digest = hash(&bytes);
        self.check_pin(digest)?;
        let kind = self.kind;
        let size = bytes.len() as u64;
        let (media, bytes) =
            tokio::task::spawn_blocking(move || (spil_media::validate(kind, &bytes), bytes))
                .await?;
        Ok((
            ResolvedAsset {
                hash: digest,
                size,
                media_type: media?,
            },
            bytes,
        ))
    }

    async fn cached(&self, store: &Store, old: &AssetLockEntry) -> Result<bool, Failure> {
        self.check_pin(old.sha256)?;
        let bytes = match store.read(old.sha256) {
            Ok(bytes) => bytes,
            Err(spil_assets::Error::Io(e)) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        if self.inspect(bytes).await?.0 != ResolvedAsset::from(old) {
            return Err(Failure::Invalid(
                "vendored blob does not match lock metadata",
            ));
        }
        Ok(true)
    }

    async fn process(
        &self,
        store: &Store,
        mode: Mode,
        old: Option<&AssetLockEntry>,
        remote: Option<&impl Remote>,
        journal: &mut impl Journal,
        report: &mut Report,
    ) -> Result<Option<(AssetLockEntry, Option<Vec<u8>>)>, Failure> {
        use Failure::Invalid;
        if let Some(conflict) = self.conflict {
            return Err(Invalid(conflict));
        }
        let refresh = matches!(mode, Mode::CheckRefresh | Mode::Refresh);
        if refresh && old.is_none() {
            return Err(Invalid("refresh requires a locked URL or path"));
        }
        let cached = match old {
            Some(entry) => self.cached(store, entry).await?,
            None => false,
        };
        let limit = byte_limit(self.kind);
        let mut etag = None;
        let bytes = match self.source {
            AssetRef::Hash { asset } => {
                report.after = Some(self.inspect(store.read(*asset)?).await?.0);
                report.outcome = Outcome::Unchanged;
                return Ok(None);
            }
            AssetRef::Path { path, .. } => store.source(path, limit)?,
            AssetRef::Url { url, .. } => {
                if cached && !refresh {
                    report.outcome = Outcome::Unchanged;
                    report.after = report.before;
                    return Ok(None);
                }
                if mode == Mode::Plan {
                    return Ok(None);
                }
                if refresh && !cached {
                    return Err(Invalid("missing vendored blob; resolve before refresh"));
                }
                let Some(remote) = remote else {
                    if refresh {
                        report.outcome = Outcome::Stale;
                    }
                    return Err(Invalid(
                        "network disabled; review the host and pass --network",
                    ));
                };
                let condition = old.filter(|_| cached).and_then(|e| e.etag.as_deref());
                report.outcome = Outcome::Fetching;
                journal.record(mode, report).await.map_err(Failure::Audit)?;
                let reply = remote.get(url, limit, condition).await;
                report.trace = reply.trace;
                etag = reply.etag;
                match reply.body {
                    Ok(Some(bytes)) => bytes,
                    Ok(None) if condition.is_some() => {
                        report.outcome = Outcome::Unchanged;
                        report.after = report.before;
                        return Ok(None);
                    }
                    Ok(None) => {
                        return Err(Invalid("unexpected HTTP 304 without a cached validator"));
                    }
                    Err(reason) => {
                        if refresh {
                            report.outcome = Outcome::Stale;
                        }
                        return Err(Failure::Fetch(reason));
                    }
                }
            }
        };
        let (asset, bytes) = self.inspect(bytes).await?;
        report.after = Some(asset);
        if self.source.remote_host().is_some()
            && !refresh
            && report.before.is_some_and(|old| old != asset)
        {
            return Err(Invalid("download does not match the missing locked blob"));
        }
        report.outcome = match report.before {
            Some(old) if old.hash != asset.hash => Outcome::Changed,
            Some(_) if cached => Outcome::Unchanged,
            _ if mode == Mode::Plan => Outcome::NeedsResolve,
            _ => Outcome::Resolved,
        };
        if matches!(mode, Mode::Plan | Mode::CheckRefresh)
            || (cached && report.after == report.before && !refresh)
        {
            return Ok(None);
        }
        let bytes = (!cached || report.after != report.before).then_some(bytes);
        let fetched_at = match self.source {
            AssetRef::Url { .. } => Some(audit::now().map_err(|e| Failure::Audit(e.into()))?),
            _ => None,
        };
        Ok(Some((
            AssetLockEntry {
                sha256: asset.hash,
                size: asset.size,
                media_type: asset.media_type,
                fetched_at,
                etag,
            },
            bytes,
        )))
    }
}

#[cfg(test)]
#[path = "resolution_tests.rs"]
mod resolution_tests;
