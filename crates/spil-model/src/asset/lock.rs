use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;

use schemars::JsonSchema;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{AssetHash, AssetSourceKey, MediaType};

/// Resolutions recorded in `assets.lock.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetLockFile {
    #[serde(deserialize_with = "read_version", serialize_with = "write_version")]
    #[schemars(extend("const" = VERSION))]
    pub version: u8,
    #[serde(deserialize_with = "read_entries", serialize_with = "write_entries")]
    pub entries: BTreeMap<AssetSourceKey, AssetLockEntry>,
}

const VERSION: u8 = 1;

fn check_version(version: u8) -> Result<u8, String> {
    if version != VERSION {
        return Err(format!(
            "unsupported asset lockfile version {version}, expected {VERSION}"
        ));
    }
    Ok(version)
}

fn read_version<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    check_version(u8::deserialize(deserializer)?).map_err(de::Error::custom)
}

fn write_version<S: Serializer>(version: &u8, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u8(check_version(*version).map_err(ser::Error::custom)?)
}

/// Content identity, sniffed media type and optional URL refresh metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetLockEntry {
    pub sha256: AssetHash,
    pub size: u64,
    pub media_type: MediaType,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_timestamp",
        serialize_with = "write_timestamp"
    )]
    #[schemars(extend("format" = "date-time"))]
    pub fetched_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
}

impl AssetLockEntry {
    fn check_source(&self, key: &AssetSourceKey) -> Result<(), String> {
        if matches!(key, AssetSourceKey::Path(_))
            && (self.fetched_at.is_some() || self.etag.is_some())
        {
            return Err(format!(
                "`fetched_at` and `etag` require a URL source, got `{key}`"
            ));
        }
        Ok(())
    }
}

type Entries = BTreeMap<AssetSourceKey, AssetLockEntry>;

fn read_entries<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Entries, D::Error> {
    struct EntriesVisitor;

    impl<'de> de::Visitor<'de> for EntriesVisitor {
        type Value = Entries;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map of asset sources to lock entries")
        }

        fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Entries, A::Error> {
            let mut entries = Entries::new();
            while let Some((key, entry)) = map.next_entry::<AssetSourceKey, AssetLockEntry>()? {
                entry.check_source(&key).map_err(de::Error::custom)?;
                // Distinct spellings of a URL can normalize to the same key.
                match entries.entry(key) {
                    Entry::Vacant(slot) => {
                        slot.insert(entry);
                    }
                    Entry::Occupied(slot) => {
                        return Err(de::Error::custom(format!(
                            "duplicate asset source `{}`",
                            slot.key()
                        )));
                    }
                }
            }
            Ok(entries)
        }
    }
    deserializer.deserialize_map(EntriesVisitor)
}

fn write_entries<S: Serializer>(entries: &Entries, serializer: S) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(entries.len()))?;
    for (key, entry) in entries {
        entry.check_source(key).map_err(ser::Error::custom)?;
        map.serialize_entry(key, entry)?;
    }
    map.end()
}

fn read_timestamp<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Option::<String>::deserialize(deserializer)?;
    check_timestamp(value.as_deref()).map_err(de::Error::custom)?;
    Ok(value)
}

fn write_timestamp<S: Serializer>(
    value: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    check_timestamp(value.as_deref()).map_err(ser::Error::custom)?;
    value.serialize(serializer)
}

fn check_timestamp(value: Option<&str>) -> Result<(), &'static str> {
    if value.is_some_and(|s| OffsetDateTime::parse(s, &Rfc3339).is_err()) {
        return Err("`fetched_at` must be an RFC 3339 timestamp");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::AssetRef;
    use serde_json::{Value, json};

    const HASH: &str = "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn entry() -> Value {
        json!({"sha256": HASH, "size": 4211, "media_type": "png"})
    }

    #[test]
    fn source_keys_are_strings_matching_the_authored_source() {
        for (input, canonical) in [
            (
                "url:https://CDN.example:443/a/../x.png?v=1",
                "url:https://cdn.example/x.png?v=1",
            ),
            (
                "url:http://lan.local:8123/a.wav",
                "url:http://lan.local:8123/a.wav",
            ),
            ("path:assets/icons/x.png", "path:assets/icons/x.png"),
        ] {
            let source = canonical.split_once(':').unwrap().1;
            let reference: AssetRef = serde_json::from_value(json!(source)).unwrap();
            let key = reference.source_key().unwrap();
            assert_eq!(serde_json::to_value(&key).unwrap(), canonical);
            assert_eq!(
                serde_json::from_value::<AssetSourceKey>(json!(input)).unwrap(),
                key
            );
        }
    }

    #[test]
    fn only_valid_prefixed_urls_and_paths_are_keys() {
        for invalid in [
            json!(HASH),
            json!("https://example.com/x.png"),
            json!("assets/x.png"),
            json!("url:ftp://example.com/x.png"),
            json!("url:https://user@example.com/"),
            json!("path:assets/../x.png"),
            json!("path:https://example.com/x.png"),
            json!("url:assets/x.png"),
            json!({"Url": "https://example.com/"}),
        ] {
            assert!(
                serde_json::from_value::<AssetSourceKey>(invalid.clone()).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn yaml_round_trip_normalizes_and_orders_keys_and_omits_absent_metadata() {
        let input = format!(
            r#"
version: 1
entries:
  "path:assets/x.png":
    sha256: {HASH}
    size: 4211
    media_type: png
  "url:https://Z.example:443/x.png":
    sha256: {HASH}
    size: 4211
    media_type: png
    fetched_at: 2026-12-17T10:02:11Z
    etag: '"abc123"'
  "url:https://a.example/x.png":
    sha256: {HASH}
    size: 4211
    media_type: png
"#
        );
        let file: AssetLockFile = serde_saphyr::from_str(&input).unwrap();
        let mut remote = entry();
        remote["fetched_at"] = json!("2026-12-17T10:02:11Z");
        remote["etag"] = json!("\"abc123\"");
        assert_eq!(
            serde_json::to_value(&file).unwrap(),
            json!({
                "version": 1,
                "entries": {
                    "url:https://a.example/x.png": entry(),
                    "url:https://z.example/x.png": remote,
                    "path:assets/x.png": entry(),
                }
            })
        );
        let output = serde_saphyr::to_string(&file).unwrap();
        assert!(output.find("url:https://a.").unwrap() < output.find("url:https://z.").unwrap());
        assert!(output.find("url:https://z.").unwrap() < output.find("path:assets/").unwrap());
        assert_eq!(
            serde_saphyr::from_str::<AssetLockFile>(&output).unwrap(),
            file
        );
    }

    #[test]
    fn requires_version_one_and_a_closed_file_shape() {
        assert!(serde_json::from_value::<AssetLockFile>(json!({"version":1,"entries":{}})).is_ok());
        for invalid in [
            json!({"version":0,"entries":{}}),
            json!({"version":2,"entries":{}}),
            json!({"entries":{}}),
            json!({"version":1}),
            json!({"version":1,"entries":{},"extra":false}),
            json!({"version":1,"entries":{"assets/a.png":entry()}}),
        ] {
            assert!(
                serde_json::from_value::<AssetLockFile>(invalid.clone()).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn refuses_to_write_an_unsupported_version() {
        let file = AssetLockFile {
            version: 2,
            entries: BTreeMap::new(),
        };
        assert!(serde_json::to_value(file).is_err());
    }

    #[test]
    fn refuses_to_write_invalid_refresh_metadata() {
        let mut metadata: AssetLockEntry = serde_json::from_value(entry()).unwrap();
        metadata.fetched_at = Some("yesterday".into());
        assert!(serde_json::to_value(&metadata).is_err());
        metadata.fetched_at = Some("2026-12-17T10:02:11Z".into());
        let file = AssetLockFile {
            version: 1,
            entries: BTreeMap::from([("path:assets/x.png".parse().unwrap(), metadata)]),
        };
        assert!(serde_json::to_value(file).is_err());
    }

    #[test]
    fn validates_entry_fields() {
        for (field, bad) in [
            ("sha256", json!("sha256:00")),
            ("size", json!(-1)),
            ("media_type", json!("image/png")),
            ("extra", json!(true)),
        ] {
            let mut invalid = entry();
            invalid[field] = bad;
            assert!(
                serde_json::from_value::<AssetLockEntry>(invalid).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn fetched_at_is_an_optional_rfc3339_timestamp() {
        let mut remote = entry();
        for valid in ["2024-02-29T23:59:59.125+02:00", "2026-01-01t00:00:00z"] {
            remote["fetched_at"] = json!(valid);
            assert!(
                serde_json::from_value::<AssetLockEntry>(remote.clone()).is_ok(),
                "{valid}"
            );
        }
        for bad in [
            "yesterday",
            "2026-02-29T10:02:11Z",
            "2026-12-17T10:02:60Z",
            "2026-12-17T24:02:11Z",
            "2026-12-17T10:02:11",
            "2026-12-17T10:02:11.Z",
            "2026-12-17T10:02:11-03:60",
        ] {
            remote["fetched_at"] = json!(bad);
            assert!(
                serde_json::from_value::<AssetLockEntry>(remote.clone()).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn rejects_duplicate_keys_after_normalization() {
        let file = json!({"version":1,"entries":{
            "url:https://CDN.example:443/x.png": entry(),
            "url:https://cdn.example/x.png": entry()
        }});
        assert!(serde_json::from_value::<AssetLockFile>(file).is_err());
    }

    #[test]
    fn path_entries_cannot_have_remote_metadata() {
        for (field, value) in [("fetched_at", "2026-12-17T10:02:11Z"), ("etag", "v1")] {
            let mut local = entry();
            local[field] = json!(value);
            let file = json!({"version":1,"entries":{"path:assets/x.png":local}});
            assert!(
                serde_json::from_value::<AssetLockFile>(file).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn schema_constrains_version_map_keys_and_entries() {
        let key = serde_json::to_value(schemars::schema_for!(AssetSourceKey)).unwrap();
        assert_eq!(key["type"], "string");
        let pattern = key["pattern"].as_str().unwrap();
        assert!(pattern.contains("url:https?://") && pattern.contains("path:assets/"));
        let schema = serde_json::to_value(schemars::schema_for!(AssetLockFile)).unwrap();
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["version"]["const"], 1);
        let entries = &schema["properties"]["entries"];
        assert_eq!(entries["additionalProperties"], false);
        assert_eq!(
            entries["patternProperties"][pattern]["$ref"],
            "#/$defs/AssetLockEntry"
        );
        let entry = &schema["$defs"]["AssetLockEntry"];
        assert_eq!(entry["additionalProperties"], false);
        assert_eq!(entry["required"], json!(["sha256", "size", "media_type"]));
        assert_eq!(entry["properties"]["fetched_at"]["format"], "date-time");
    }
}
