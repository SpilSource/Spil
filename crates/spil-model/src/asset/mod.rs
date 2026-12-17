//! Asset references: how config points at icons, sounds and images.
//!
//! Everything here is pure data and validation. Fetching, hashing and storage belong to the hub.

mod error;
mod lock;
mod media;
mod path;
mod reference;
mod web_url;

pub use error::{AssetRefError, PathError, UrlError};
pub use lock::{AssetLockEntry, AssetLockFile};
pub use media::{AssetKind, MediaType};
pub use path::AssetPath;
pub use reference::{AssetRef, AssetSourceKey};
pub use spil_protocol::asset::AssetHash;
pub use web_url::AssetUrl;

pub(crate) const MAX_URL_LEN: usize = 2048;
pub(crate) const MAX_PATH_LEN: usize = 512;
pub(crate) const MAX_SEGMENT_LEN: usize = 255;
pub(crate) const EXTENSIONS: [&str; 10] = [
    "png", "jpg", "jpeg", "webp", "gif", "svg", "wav", "ogg", "mp3", "flac",
];
