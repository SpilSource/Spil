//! Spil wire protocol: JSON-RPC 2.0 over WebSocket.
//!
//! Text frames carry JSON-RPC messages. Binary frames are reserved for bitmaps and asset
//! chunks and are not yet specified.
//!
//! Sequence numbers (`u64`) are emitted as JSON numbers and must stay at or below 2^53 so
//! TypeScript consumers, which generate `number` for them, do not lose precision.

pub mod action;
pub mod asset;
pub mod capabilities;
pub mod handshake;
pub mod ids;
pub mod input;
pub mod jsonrpc;
pub mod methods;
pub mod render;
pub mod state;
pub mod stream;
pub mod surface;
pub mod version;

pub use action::{ActionAck, ActionInvoke, ActionLifecycle, ActionPhase, InvocationId};
pub use asset::{AssetHash, InvalidAssetHash};
pub use capabilities::{
    ActionDecl, Capabilities, CatalogInfo, CatalogKind, CatalogPage, CatalogQuery, EventDecl,
    SideEffect, StateKeyDecl, StateType,
};
pub use handshake::{Credential, Hello, Role, Scope, SecretString, Welcome};
pub use ids::{ControlId, NodeId, StreamId, SurfaceId};
pub use input::{InputEvent, InputKind};
pub use jsonrpc::{
    ErrorObject, JsonRpcVersion, Message, Notification, Request, RequestId, Response,
};
pub use methods::{ConnectorEvent, RpcMethod, RpcNotification, SnapshotRequest};
pub use render::{ControlContent, ControlRender, RenderDiff, RichButton};
pub use state::{StatePath, StateValue};
pub use stream::{DeltaVerdict, SequenceTracker, StateDelta, StateSnapshot};
pub use surface::{
    ControlDecl, ControlKind, DisplayTier, GridPos, GridSize, SurfaceDecl, SurfaceError,
};
pub use version::{PROTOCOL_VERSION, ProtocolVersion, VersionMismatch, negotiate};

use ts_rs::TS;

/// Writes TypeScript definitions for every root wire type, and their dependencies, into
/// the output directory configured on `cfg`.
pub fn export_typescript(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    Message::export_all(cfg)?;
    Hello::export_all(cfg)?;
    Welcome::export_all(cfg)?;
    SnapshotRequest::export_all(cfg)?;
    StateSnapshot::export_all(cfg)?;
    StateDelta::export_all(cfg)?;
    ActionInvoke::export_all(cfg)?;
    ActionAck::export_all(cfg)?;
    ActionLifecycle::export_all(cfg)?;
    InputEvent::export_all(cfg)?;
    RenderDiff::export_all(cfg)?;
    ConnectorEvent::export_all(cfg)?;
    CatalogQuery::export_all(cfg)?;
    CatalogPage::export_all(cfg)?;
    SurfaceDecl::export_all(cfg)?;
    methods::LayoutInfo::export_all(cfg)?;
    methods::LayoutSelect::export_all(cfg)?;
    Capabilities::export_all(cfg)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir()
                .join(format!("spil-protocol-ts-{}-{nanos}", std::process::id()));
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ts_files(dir: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(ts_files(&path));
            } else {
                files.push(path);
            }
        }
        files
    }

    fn contains_any_type(source: &str) -> bool {
        source
            .lines()
            .map(str::trim_start)
            .filter(|line| {
                !(line.starts_with("//") || line.starts_with('*') || line.starts_with("/*"))
            })
            .flat_map(|line| line.split(|c: char| !(c.is_alphanumeric() || c == '_')))
            .any(|word| word == "any")
    }

    #[test]
    fn typescript_export_writes_root_types_without_any() {
        let dir = TempDir::new();
        let cfg = ts_rs::Config::new()
            .with_large_int("number")
            .with_out_dir(dir.path());
        export_typescript(&cfg).unwrap();

        for expected in [
            "Hello.ts",
            "Welcome.ts",
            "Message.ts",
            "StateSnapshot.ts",
            "StateDelta.ts",
            "ActionLifecycle.ts",
            "InputEvent.ts",
            "RenderDiff.ts",
            "SurfaceDecl.ts",
            "Capabilities.ts",
            "CatalogPage.ts",
            "StateValue.ts",
        ] {
            assert!(dir.path().join(expected).is_file(), "missing {expected}");
        }

        let files = ts_files(dir.path());
        assert!(files.len() > 20, "only {} files exported", files.len());
        for path in files {
            let source = std::fs::read_to_string(&path).unwrap();
            assert!(
                !contains_any_type(&source),
                "{} uses `any`:\n{source}",
                path.display()
            );
        }
    }

    #[test]
    fn u64_sequence_numbers_export_as_number() {
        let dir = TempDir::new();
        let cfg = ts_rs::Config::new()
            .with_large_int("number")
            .with_out_dir(dir.path());
        export_typescript(&cfg).unwrap();
        let delta = std::fs::read_to_string(dir.path().join("StateDelta.ts")).unwrap();
        assert!(delta.contains("seq: number"), "{delta}");
    }
}
