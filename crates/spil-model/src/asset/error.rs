/// Why a string is not an acceptable asset URL.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UrlError {
    #[error("not a valid URL ({0})")]
    Unparseable(url::ParseError),
    #[error("scheme `{0}` is not allowed (use https or http)")]
    UnsupportedScheme(String),
    #[error("userinfo is not allowed")]
    Userinfo,
    #[error("fragment is not allowed")]
    Fragment,
    #[error("longer than {} bytes", crate::asset::MAX_URL_LEN)]
    TooLong,
}

/// Why a string is not an acceptable repo-relative asset path.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("must start with `assets/`")]
    MissingPrefix,
    #[error("longer than {} bytes", crate::asset::MAX_PATH_LEN)]
    TooLong,
    #[error("a segment is longer than {} bytes", crate::asset::MAX_SEGMENT_LEN)]
    SegmentTooLong,
    #[error("contains an empty segment")]
    EmptySegment,
    #[error("contains a `..` segment")]
    ParentDir,
    #[error("segment `{0}` starts with a dot")]
    HiddenSegment(String),
    #[error("contains a backslash")]
    Backslash,
    #[error("contains a colon")]
    Colon,
    #[error("segment `{segment}` contains invalid character {ch:?}")]
    InvalidChar { segment: String, ch: char },
    #[error("`{0}` is a reserved name on Windows")]
    ReservedName(String),
    #[error("extension must be one of {}", crate::asset::EXTENSIONS.join(", "))]
    BadExtension,
}

/// Everything that can be wrong with an authored asset reference.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssetRefError {
    #[error("asset reference needs one of `asset`, `url` or `path`")]
    NoSource,
    #[error("asset reference has more than one of `asset`, `url`, `path`; use exactly one")]
    MultipleSources,
    #[error("`sha256` is only valid next to `url` or `path` (`asset` already is a hash)")]
    Sha256WithAsset,
    #[error("expected `sha256:` followed by 64 lowercase hex digits")]
    BadHash,
    #[error("invalid url: {0}")]
    BadUrl(#[from] UrlError),
    #[error("invalid path: {0}")]
    BadPath(#[from] PathError),
    #[error("asset source key must start with `url:` or `path:`")]
    BadSourceKeyPrefix,
    #[error(
        "unrecognized asset reference {0:?}: expected `sha256:<hex>`, an http(s) URL or a path starting with `assets/`"
    )]
    UnknownScheme(String),
}

impl From<spil_protocol::asset::InvalidAssetHash> for AssetRefError {
    fn from(_: spil_protocol::asset::InvalidAssetHash) -> Self {
        Self::BadHash
    }
}
