//! Offline asset planning and audited resolution on the hub machine.
//!
//! Pass a complete batch of typed consumers. The caller serializes writers to
//! the store. A failed batch may leave unreferenced blobs, never a partial lock.

mod audit;
mod resolve;

pub use audit::{Audit, Record};
pub use resolve::{byte_limit, plan, resolve, resolve_reviewed};

use serde::{Deserialize, Serialize};
use spil_model::asset::{AssetHash, AssetKind, AssetLockEntry, AssetRef, MediaType};
use spil_model::button::{ActionStep, Button, Icon};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub source: AssetRef,
    pub kind: AssetKind,
}

impl Request {
    pub fn for_button(button: &Button) -> Result<Vec<Self>, serde_json::Error> {
        let mut requests = Vec::new();
        if let Some(Icon::Asset(source)) = &button.icon {
            requests.push(Self {
                source: source.clone(),
                kind: AssetKind::Icon,
            });
        }
        for step in button.all_steps() {
            if let ActionStep::Invoke(call) = step
                && call.action == "audio.play"
                && let Some(sound) = call.params.get("sound")
            {
                requests.push(Self {
                    source: serde_json::from_value(sound.clone())?,
                    kind: AssetKind::Sound,
                });
            }
        }
        Ok(requests)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Read and validate local sources and vendored blobs only.
    Plan,
    /// Resolve missing sources, preserving URL locks and applying path edits.
    Apply,
    /// Re-read locked paths and conditionally fetch locked URLs without publishing.
    CheckRefresh,
    /// Like CheckRefresh, publishing the new lock if every request succeeds.
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Fetching,
    NeedsResolve,
    Unchanged,
    Resolved,
    Changed,
    Failed,
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedAsset {
    pub hash: AssetHash,
    pub size: u64,
    pub media_type: MediaType,
}

impl From<&AssetLockEntry> for ResolvedAsset {
    fn from(entry: &AssetLockEntry) -> Self {
        Self {
            hash: entry.sha256,
            size: entry.size,
            media_type: entry.media_type,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub source: String,
    pub kind: AssetKind,
    pub host: Option<String>,
    pub before: Option<ResolvedAsset>,
    pub after: Option<ResolvedAsset>,
    pub outcome: Outcome,
    pub trace: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("asset resolution failed; lock unchanged")]
    Rejected(Vec<Report>),
    #[error(transparent)]
    Store(#[from] spil_assets::Error),
    #[error("asset audit: {0}")]
    Database(#[from] sqlx::Error),
    #[error("asset audit record: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid timestamp: {0}")]
    Timestamp(#[from] time::error::Format),
    #[error("asset lock or reviewed content changed; plan again")]
    Conflict,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_typed_fields_are_sources_including_variant_sounds() {
        let button = serde_json::from_value(json!({
            "id": "test", "icon": "assets/mute.png",
            "actions": [{"connector":"pc", "action":"open", "params":{"sound":"https://ignore.example"}}],
            "variants": [{"when":{"state":"pc.ready", "eq":true}, "actions":[
                {"connector":"pc", "action":"audio.play", "params":{"sound":{"url":"https://Media.example/key.wav"}}}
            ]}]
        })).unwrap();
        let requests = Request::for_button(&button).unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].kind, AssetKind::Icon);
        assert_eq!(requests[1].kind, AssetKind::Sound);
        assert_eq!(requests[1].source.remote_host(), Some("media.example"));
    }
}
