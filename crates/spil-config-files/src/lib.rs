//! Managed Spil configuration files and semantic plan changes.

use std::{collections::BTreeMap, io};

use spil_model::config::ValidationError;

mod codec;
mod diff;
mod tree;

pub use codec::{canonical, parse};
pub use diff::{Change, diff};
pub use tree::read;

/// Exact bytes indexed by slash-separated paths relative to `spil.d`.
pub type Files = BTreeMap<String, Vec<u8>>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io { path: String, source: io::Error },
    #[error("{path}: {reason}")]
    Invalid { path: String, reason: &'static str },
    #[error("{path}: {source}")]
    Json {
        path: String,
        source: serde_json::Error,
    },
    #[error("{path}: {source}")]
    Yaml {
        path: String,
        source: Box<serde_saphyr::Error>,
    },
    #[error("{path}: {source}")]
    Encode {
        path: String,
        source: serde_saphyr::SerializeError,
    },
    #[error("duplicate id {location} in {first} and {second}")]
    Duplicate {
        location: String,
        first: String,
        second: String,
    },
    #[error("{}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"))]
    Validation(Vec<ValidationError>),
}

fn invalid(path: &str, reason: &'static str) -> Error {
    Error::Invalid {
        path: path.into(),
        reason,
    }
}

const FILE_LIMIT: usize = 1024 * 1024;
const TOTAL_LIMIT: usize = 16 * FILE_LIMIT;
const FILE_COUNT: usize = 4096;

#[derive(Default)]
struct Budget {
    bytes: usize,
    count: usize,
}

impl Budget {
    fn charge(&mut self, path: &str, len: usize) -> Result<(), Error> {
        if len > FILE_LIMIT {
            return Err(invalid(path, "file exceeds 1 MiB"));
        }
        self.bytes += len;
        self.count += 1;
        if self.bytes > TOTAL_LIMIT {
            return Err(invalid(path, "configuration exceeds 16 MiB"));
        }
        if self.count > FILE_COUNT {
            return Err(invalid(path, "configuration exceeds 4096 files"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
