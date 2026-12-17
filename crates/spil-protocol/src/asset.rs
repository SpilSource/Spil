//! Content-addressed asset references shared by the config model and the wire protocol.

use std::borrow::Cow;
use std::fmt::{self, Write as _};
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const PREFIX: &str = "sha256:";
const PATTERN: &str = "^sha256:[0-9a-f]{64}$";

/// The text is not `sha256:` followed by 64 lowercase hex digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("expected `sha256:` followed by 64 lowercase hex digits")]
pub struct InvalidAssetHash;

/// A SHA-256 content hash, written `sha256:` followed by 64 lowercase hex digits.
///
/// One spelling per hash: uppercase, other algorithms and base64 are rejected.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(try_from = "String", into = "String")]
#[ts(type = "string")]
pub struct AssetHash([u8; 32]);

impl AssetHash {
    pub fn from_digest(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn hex(&self) -> String {
        self.0
            .iter()
            .fold(String::with_capacity(64), |mut out, byte| {
                let _ = write!(out, "{byte:02x}");
                out
            })
    }
}

fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

impl FromStr for AssetHash {
    type Err = InvalidAssetHash;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let hex = s.strip_prefix(PREFIX).ok_or(InvalidAssetHash)?;
        if hex.len() != 64 {
            return Err(InvalidAssetHash);
        }
        let mut digest = [0u8; 32];
        for (byte, pair) in digest.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
            let (Some(high), Some(low)) = (hex_value(pair[0]), hex_value(pair[1])) else {
                return Err(InvalidAssetHash);
            };
            *byte = high << 4 | low;
        }
        Ok(Self(digest))
    }
}

impl TryFrom<String> for AssetHash {
    type Error = InvalidAssetHash;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<AssetHash> for String {
    fn from(value: AssetHash) -> Self {
        value.to_string()
    }
}

impl fmt::Display for AssetHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}{}", self.hex())
    }
}

impl fmt::Debug for AssetHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AssetHash({self})")
    }
}

impl JsonSchema for AssetHash {
    fn schema_name() -> Cow<'static, str> {
        "AssetHash".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": PATTERN,
            "description": "Content hash: `sha256:` followed by 64 lowercase hex digits."
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HEX: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    #[test]
    fn parses_canonical_form() {
        let hash: AssetHash = format!("sha256:{HEX}").parse().unwrap();
        assert_eq!(hash.hex(), HEX);
        assert_eq!(hash.as_bytes()[0], 0x9f);
        assert_eq!(hash.as_bytes()[31], 0x08);
    }

    #[test]
    fn displays_canonical_form() {
        let hash = AssetHash::from_digest([0xab; 32]);
        assert_eq!(hash.to_string(), format!("sha256:{}", "ab".repeat(32)));
    }

    #[test]
    fn rejects_everything_but_the_canonical_form() {
        let upper = format!("sha256:{}", HEX.to_uppercase());
        let short = format!("sha256:{}", &HEX[..62]);
        let long = format!("sha256:{HEX}00");
        let other_algo = format!("sha512:{HEX}");
        let bare = HEX.to_owned();
        let non_hex = format!("sha256:{}", "g".repeat(64));
        let multibyte = format!("sha256:{}é", "a".repeat(63));
        for bad in [
            &upper,
            &short,
            &long,
            &other_algo,
            &bare,
            &non_hex,
            &multibyte,
        ] {
            let err = bad.parse::<AssetHash>().unwrap_err();
            assert_eq!(
                err.to_string(),
                "expected `sha256:` followed by 64 lowercase hex digits",
                "input {bad:?}"
            );
        }
        assert!("".parse::<AssetHash>().is_err());
    }

    #[test]
    fn serde_uses_the_string_form() {
        let hash: AssetHash = serde_json::from_value(json!(format!("sha256:{HEX}"))).unwrap();
        assert_eq!(
            serde_json::to_value(hash).unwrap(),
            json!(format!("sha256:{HEX}"))
        );
        assert!(serde_json::from_value::<AssetHash>(json!("sha256:xyz")).is_err());
    }

    #[test]
    fn schema_carries_the_pattern() {
        let schema = serde_json::to_value(schemars::schema_for!(AssetHash)).unwrap();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["pattern"], "^sha256:[0-9a-f]{64}$");
    }

    #[test]
    fn typescript_type_is_string() {
        use ts_rs::TS;
        assert_eq!(AssetHash::inline(&ts_rs::Config::default()), "string");
    }
}
