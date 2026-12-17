use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use ts_rs::TS;

use super::{AssetHash, AssetPath, AssetRefError, AssetUrl};

const FIELDS: &[&str] = &["asset", "url", "path", "sha256"];

/// An asset as authored in config: exactly one of a content hash, a URL or a repo path.
///
/// A bare string is accepted as sugar (`sha256:...`, `http(s)://...` or `assets/...`) but is
/// always written back in the map form.
#[derive(Debug, Clone, PartialEq, Eq, TS)]
#[ts(
    type = "{ asset: string } | { url: string, sha256?: string } | { path: string, sha256?: string } | string"
)]
pub enum AssetRef {
    Hash {
        asset: AssetHash,
    },
    Url {
        url: AssetUrl,
        sha256: Option<AssetHash>,
    },
    Path {
        path: AssetPath,
        sha256: Option<AssetHash>,
    },
}

/// Identifies a source that needs resolving to a hash, e.g. `url:https://...`.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
#[schemars(extend("pattern" = source_key_pattern()))]
pub enum AssetSourceKey {
    Url(AssetUrl),
    Path(AssetPath),
}

fn source_key_pattern() -> String {
    let path = super::path::SCHEMA_PATTERN.trim_start_matches('^');
    format!(r"^url:https?://[^#\s]+$|^path:{path}")
}

impl FromStr for AssetSourceKey {
    type Err = AssetRefError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.split_once(':') {
            Some(("url", url)) => Ok(Self::Url(url.parse()?)),
            Some(("path", path)) => Ok(Self::Path(path.parse()?)),
            _ => Err(AssetRefError::BadSourceKeyPrefix),
        }
    }
}

impl TryFrom<String> for AssetSourceKey {
    type Error = AssetRefError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<AssetSourceKey> for String {
    fn from(value: AssetSourceKey) -> Self {
        value.to_string()
    }
}

impl fmt::Display for AssetSourceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url(url) => write!(f, "url:{url}"),
            Self::Path(path) => write!(f, "path:{path}"),
        }
    }
}

impl AssetRef {
    /// The source that must be resolved to a hash; `None` when the reference already is one.
    pub fn source_key(&self) -> Option<AssetSourceKey> {
        match self {
            Self::Hash { .. } => None,
            Self::Url { url, .. } => Some(AssetSourceKey::Url(url.clone())),
            Self::Path { path, .. } => Some(AssetSourceKey::Path(path.clone())),
        }
    }

    /// The hash the content must match: the reference itself, or an inline `sha256` pin.
    pub fn pin(&self) -> Option<&AssetHash> {
        match self {
            Self::Hash { asset } => Some(asset),
            Self::Url { sha256, .. } | Self::Path { sha256, .. } => sha256.as_ref(),
        }
    }

    /// Host that would be contacted to resolve this reference.
    pub fn remote_host(&self) -> Option<&str> {
        match self {
            Self::Url { url, .. } => Some(url.host()),
            Self::Hash { .. } | Self::Path { .. } => None,
        }
    }

    pub(crate) fn from_sugar(s: &str) -> Result<Self, AssetRefError> {
        if s.starts_with("sha256:") {
            Ok(Self::Hash { asset: s.parse()? })
        } else if s.starts_with("https://") || s.starts_with("http://") {
            Ok(Self::Url {
                url: s.parse()?,
                sha256: None,
            })
        } else if s.starts_with("assets/") {
            Ok(Self::Path {
                path: s.parse()?,
                sha256: None,
            })
        } else {
            Err(AssetRefError::UnknownScheme(s.to_owned()))
        }
    }

    fn from_fields(fields: RawFields) -> Result<Self, AssetRefError> {
        let RawFields {
            asset,
            url,
            path,
            sha256,
        } = fields;
        let sources = [asset.is_some(), url.is_some(), path.is_some()];
        match sources.into_iter().filter(|present| *present).count() {
            0 => return Err(AssetRefError::NoSource),
            1 => {}
            _ => return Err(AssetRefError::MultipleSources),
        }
        let pin = sha256.map(|s| s.parse::<AssetHash>()).transpose()?;
        match (asset, url, path) {
            (Some(_), ..) if pin.is_some() => Err(AssetRefError::Sha256WithAsset),
            (Some(asset), ..) => Ok(Self::Hash {
                asset: asset.parse()?,
            }),
            (None, Some(url), _) => Ok(Self::Url {
                url: url.parse()?,
                sha256: pin,
            }),
            (None, None, Some(path)) => Ok(Self::Path {
                path: path.parse()?,
                sha256: pin,
            }),
            (None, None, None) => Err(AssetRefError::NoSource),
        }
    }

    /// Reads the map form, optionally after the caller already consumed the first key.
    pub(crate) fn visit_map_after<'de, A: MapAccess<'de>>(
        first_key: Option<String>,
        mut map: A,
    ) -> Result<Self, A::Error> {
        let mut fields = RawFields::default();
        let mut pending = first_key;
        loop {
            let key = match pending.take() {
                Some(key) => key,
                None => match map.next_key::<String>()? {
                    Some(key) => key,
                    None => break,
                },
            };
            let slot = match key.as_str() {
                "asset" => (&mut fields.asset, "asset"),
                "url" => (&mut fields.url, "url"),
                "path" => (&mut fields.path, "path"),
                "sha256" => (&mut fields.sha256, "sha256"),
                _ => return Err(de::Error::unknown_field(&key, FIELDS)),
            };
            if slot.0.is_some() {
                return Err(de::Error::duplicate_field(slot.1));
            }
            *slot.0 = Some(map.next_value()?);
        }
        Self::from_fields(fields).map_err(de::Error::custom)
    }
}

#[derive(Default)]
struct RawFields {
    asset: Option<String>,
    url: Option<String>,
    path: Option<String>,
    sha256: Option<String>,
}

struct AssetRefVisitor;

impl<'de> Visitor<'de> for AssetRefVisitor {
    type Value = AssetRef;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an asset reference: a string or a map with `asset`, `url` or `path`")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        AssetRef::from_sugar(v).map_err(E::custom)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        AssetRef::visit_map_after(None, map)
    }
}

impl<'de> Deserialize<'de> for AssetRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(AssetRefVisitor)
    }
}

impl Serialize for AssetRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Hash { asset } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("asset", asset)?;
                map.end()
            }
            Self::Url { url, sha256 } => serialize_pinned(serializer, "url", url, sha256.as_ref()),
            Self::Path { path, sha256 } => {
                serialize_pinned(serializer, "path", path, sha256.as_ref())
            }
        }
    }
}

fn serialize_pinned<S: Serializer>(
    serializer: S,
    key: &'static str,
    source: &impl Serialize,
    pin: Option<&AssetHash>,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(1 + usize::from(pin.is_some())))?;
    map.serialize_entry(key, source)?;
    if let Some(pin) = pin {
        map.serialize_entry("sha256", pin)?;
    }
    map.end()
}

impl JsonSchema for AssetRef {
    fn schema_name() -> Cow<'static, str> {
        "AssetRef".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let hash = generator.subschema_for::<AssetHash>();
        let url = generator.subschema_for::<AssetUrl>();
        let path = generator.subschema_for::<AssetPath>();
        json_schema!({
            "oneOf": [
                {
                    "type": "object",
                    "properties": { "asset": hash },
                    "required": ["asset"],
                    "additionalProperties": false
                },
                {
                    "type": "object",
                    "properties": { "url": url, "sha256": hash },
                    "required": ["url"],
                    "additionalProperties": false
                },
                {
                    "type": "object",
                    "properties": { "path": path, "sha256": hash },
                    "required": ["path"],
                    "additionalProperties": false
                },
                {
                    "type": "string",
                    "pattern": "^(sha256:[0-9a-f]{64}|https?://.+|assets/.+)$",
                    "description": "Shorthand for the map form: a hash, an http(s) URL or an `assets/` path."
                }
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HEX: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn hash() -> AssetHash {
        format!("sha256:{HEX}").parse().unwrap()
    }

    fn parse(value: serde_json::Value) -> Result<AssetRef, String> {
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    fn err(value: serde_json::Value) -> String {
        parse(value).unwrap_err()
    }

    #[test]
    fn parses_the_hash_form() {
        let r = parse(json!({"asset": format!("sha256:{HEX}")})).unwrap();
        assert_eq!(r, AssetRef::Hash { asset: hash() });
    }

    #[test]
    fn parses_url_with_and_without_pin() {
        let plain = parse(json!({"url": "https://cdn.example.com/mute.png"})).unwrap();
        assert_eq!(plain.remote_host(), Some("cdn.example.com"));
        assert_eq!(plain.pin(), None);
        let pinned = parse(
            json!({"url": "https://cdn.example.com/mute.png", "sha256": format!("sha256:{HEX}")}),
        )
        .unwrap();
        assert_eq!(pinned.pin(), Some(&hash()));
    }

    #[test]
    fn parses_path_with_and_without_pin() {
        let plain = parse(json!({"path": "assets/icons/mute.png"})).unwrap();
        assert_eq!(plain.remote_host(), None);
        let pinned =
            parse(json!({"path": "assets/icons/mute.png", "sha256": format!("sha256:{HEX}")}))
                .unwrap();
        assert_eq!(pinned.pin(), Some(&hash()));
    }

    #[test]
    fn bare_strings_are_sugar_for_the_map_forms() {
        let sugar_hash = parse(json!(format!("sha256:{HEX}"))).unwrap();
        assert_eq!(
            serde_json::to_value(&sugar_hash).unwrap(),
            json!({"asset": format!("sha256:{HEX}")})
        );
        let sugar_url = parse(json!("https://cdn.example.com/a.png")).unwrap();
        assert_eq!(
            serde_json::to_value(&sugar_url).unwrap(),
            json!({"url": "https://cdn.example.com/a.png"})
        );
        let sugar_http = parse(json!("http://homeassistant.local:8123/x.wav")).unwrap();
        assert_eq!(
            serde_json::to_value(&sugar_http).unwrap(),
            json!({"url": "http://homeassistant.local:8123/x.wav"})
        );
        let sugar_path = parse(json!("assets/icons/mute.png")).unwrap();
        assert_eq!(
            serde_json::to_value(&sugar_path).unwrap(),
            json!({"path": "assets/icons/mute.png"})
        );
    }

    #[test]
    fn serializes_pins_and_skips_absent_ones() {
        let r = AssetRef::Path {
            path: "assets/a.png".parse().unwrap(),
            sha256: Some(hash()),
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({"path": "assets/a.png", "sha256": format!("sha256:{HEX}")})
        );
    }

    #[test]
    fn every_shape_round_trips() {
        for value in [
            json!({"asset": format!("sha256:{HEX}")}),
            json!({"url": "https://cdn.example.com/a.png"}),
            json!({"url": "https://cdn.example.com/a.png", "sha256": format!("sha256:{HEX}")}),
            json!({"path": "assets/a.png"}),
            json!({"path": "assets/a.png", "sha256": format!("sha256:{HEX}")}),
        ] {
            let r = parse(value.clone()).unwrap();
            assert_eq!(serde_json::to_value(&r).unwrap(), value);
        }
    }

    #[test]
    fn error_no_source() {
        let msg = "asset reference needs one of `asset`, `url` or `path`";
        assert!(err(json!({})).contains(msg));
        assert!(err(json!({"sha256": format!("sha256:{HEX}")})).contains(msg));
    }

    #[test]
    fn error_multiple_sources() {
        let msg = "asset reference has more than one of `asset`, `url`, `path`; use exactly one";
        assert!(
            err(json!({"url": "https://a.example/x.png", "path": "assets/x.png"})).contains(msg)
        );
        assert!(
            err(json!({"asset": format!("sha256:{HEX}"), "path": "assets/x.png"})).contains(msg)
        );
    }

    #[test]
    fn error_sha256_with_asset() {
        let e = err(json!({"asset": format!("sha256:{HEX}"), "sha256": format!("sha256:{HEX}")}));
        assert!(
            e.contains(
                "`sha256` is only valid next to `url` or `path` (`asset` already is a hash)"
            ),
            "{e}"
        );
    }

    #[test]
    fn error_bad_hash() {
        let msg = "expected `sha256:` followed by 64 lowercase hex digits";
        assert!(err(json!({"asset": "sha256:ABC"})).contains(msg));
        assert!(err(json!({"url": "https://a.example/x.png", "sha256": "nope"})).contains(msg));
        assert!(err(json!("sha256:short")).contains(msg));
    }

    #[test]
    fn error_bad_url_names_the_reason() {
        assert!(
            err(json!({"url": "ftp://a.example/x.png"}))
                .contains("invalid url: scheme `ftp` is not allowed (use https or http)")
        );
        assert!(
            err(json!({"url": "https://u:p@a.example/x.png"}))
                .contains("invalid url: userinfo is not allowed")
        );
        assert!(
            err(json!("https://a.example/x.png#frag"))
                .contains("invalid url: fragment is not allowed")
        );
    }

    #[test]
    fn error_bad_path_names_the_reason() {
        assert!(
            err(json!({"path": "icons/x.png"})).contains("invalid path: must start with `assets/`")
        );
        assert!(
            err(json!({"path": "assets/../x.png"}))
                .contains("invalid path: contains a `..` segment")
        );
        assert!(err(json!("assets/x.exe")).contains("invalid path: extension must be one of"));
    }

    #[test]
    fn error_unknown_scheme() {
        let e = err(json!("ftp://example.com/x.png"));
        assert!(
            e.contains("unrecognized asset reference \"ftp://example.com/x.png\": expected `sha256:<hex>`, an http(s) URL or a path starting with `assets/`"),
            "{e}"
        );
        assert!(err(json!("mute.png")).contains("unrecognized asset reference"));
        assert!(err(json!("")).contains("unrecognized asset reference"));
    }

    #[test]
    fn unknown_keys_and_wrong_types_are_reported() {
        assert!(
            err(json!({"url": "https://a.example/x.png", "etag": "x"}))
                .contains("unknown field `etag`")
        );
        assert!(err(json!({"url": 5})).contains("invalid type"));
        assert!(err(json!(5)).contains("invalid type"));
    }

    #[test]
    fn duplicate_keys_are_rejected() {
        let e = serde_json::from_str::<AssetRef>(
            r#"{"url": "https://a.example/x.png", "url": "https://b.example/x.png"}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("duplicate field `url`"), "{e}");
    }

    #[test]
    fn source_keys_identify_remote_and_path_sources() {
        let url = parse(json!({"url": "https://Cdn.example.com/a.png"})).unwrap();
        assert_eq!(
            url.source_key().unwrap().to_string(),
            "url:https://cdn.example.com/a.png"
        );
        let path = parse(json!({"path": "assets/a.png"})).unwrap();
        assert_eq!(path.source_key().unwrap().to_string(), "path:assets/a.png");
        let hash_ref = parse(json!({"asset": format!("sha256:{HEX}")})).unwrap();
        assert_eq!(hash_ref.source_key(), None);
        assert_eq!(hash_ref.pin(), Some(&hash()));
        assert_eq!(hash_ref.remote_host(), None);
    }

    #[test]
    fn schema_is_a_one_of_of_three_closed_objects_and_a_string() {
        let schema = serde_json::to_value(schemars::schema_for!(AssetRef)).unwrap();
        let one_of = schema["oneOf"].as_array().unwrap();
        assert_eq!(one_of.len(), 4);
        let objects: Vec<_> = one_of.iter().filter(|s| s["type"] == "object").collect();
        assert_eq!(objects.len(), 3);
        for o in &objects {
            assert_eq!(o["additionalProperties"], false);
        }
        assert_eq!(objects[0]["required"], json!(["asset"]));
        assert_eq!(objects[1]["required"], json!(["url"]));
        assert_eq!(objects[2]["required"], json!(["path"]));
        assert!(objects[0]["properties"].get("sha256").is_none());
        assert!(objects[1]["properties"].get("sha256").is_some());
        assert!(objects[2]["properties"].get("sha256").is_some());
        assert!(one_of.iter().any(|s| s["type"] == "string"));
    }

    #[test]
    fn typescript_is_a_union() {
        use ts_rs::TS;
        let ts = AssetRef::inline(&ts_rs::Config::default());
        assert!(ts.contains("{ asset: string }"), "{ts}");
        assert!(ts.contains("{ url: string, sha256?: string }"), "{ts}");
        assert!(ts.contains("{ path: string, sha256?: string }"), "{ts}");
        assert!(ts.ends_with("| string"), "{ts}");
    }
}
