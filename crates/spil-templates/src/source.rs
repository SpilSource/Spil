//! Read template data from a single remote Git revision.

use std::collections::BTreeMap;

mod pack;
mod reference;
#[cfg(test)]
mod tests;
mod transport;
mod tree;
mod wire;

#[derive(Debug)]
pub(super) struct Source {
    pub commit: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug, thiserror::Error, Eq, PartialEq)]
pub enum SourceError {
    #[error("invalid template Git reference")]
    InvalidReference,
    #[error("template revision not found")]
    MissingRevision,
    #[error("ambiguous template revision; specify a full commit ID")]
    AmbiguousRevision,
    #[error("invalid Git object in template source")]
    InvalidObject,
    #[error("template directory not found")]
    MissingSubpath,
    #[error("missing template.yaml")]
    MissingManifest,
    #[error("unsafe template tree entry")]
    UnsafeEntry,
    #[error("template source exceeds import limits")]
    Limit,
    #[error("template Git transport or host verification failed")]
    Transport,
    #[error("template Git request timed out")]
    Timeout,
    #[error("cannot create temporary Git object storage")]
    Storage,
}

type Result<T> = std::result::Result<T, SourceError>;

const MIB: usize = 1024 * 1024;

impl From<git2::Error> for SourceError {
    fn from(_: git2::Error) -> Self {
        Self::InvalidObject
    }
}

impl From<std::io::Error> for SourceError {
    fn from(_: std::io::Error) -> Self {
        Self::Transport
    }
}

pub(super) fn same_origin(current: &str, candidate: &str) -> Result<bool> {
    let a = reference::parse(current)?;
    let b = reference::parse(candidate)?;
    Ok(a.host.eq_ignore_ascii_case(b.host)
        && a.port == b.port
        && a.user == b.user
        && a.path == b.path
        && a.subpath == b.subpath)
}

pub(super) fn fetch(input: &str) -> Result<Source> {
    let remote = reference::parse(input)?;
    // Both the async CLI and the blocking editor call this API. Keep network
    // timeouts on a private runtime rather than nesting an existing one.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let result = runtime.block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(30),
                        transport::download(&remote),
                    )
                    .await
                });
                runtime.shutdown_background();
                let (id, body) = result.map_err(|_| SourceError::Timeout)??;
                pack::read(wire::response(&body)?, id, remote.subpath)
            })
            .join()
            .map_err(|_| SourceError::Transport)?
    })
}
