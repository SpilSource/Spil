//! State primitives shared by the protocol and the config model.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Regex equivalent of [`StatePath`] validation, published in the JSON Schema.
pub const STATE_PATH_PATTERN: &str = r"^[a-z0-9][a-z0-9_-]*\.[A-Za-z0-9_-]+(\.[A-Za-z0-9_-]+)*$";

/// A fully qualified state key: `<source>.<key>`.
///
/// `source` is a connector or machine-group id. `key` is the connector's own key and may
/// itself contain dots (Home Assistant entity ids such as `sensor.co2`), so the path is split
/// at the first dot only.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(try_from = "String", into = "String")]
#[ts(type = "string")]
pub struct StatePath {
    raw: String,
    dot: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "invalid state path {input:?}: expected `<source>.<key>` (source: lowercase a-z, 0-9, `_`, `-`)"
)]
pub struct InvalidStatePath {
    input: String,
}

impl StatePath {
    pub fn source(&self) -> &str {
        &self.raw[..self.dot]
    }

    pub fn key(&self) -> &str {
        &self.raw[self.dot + 1..]
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }
}

fn is_source_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-'
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

impl FromStr for StatePath {
    type Err = InvalidStatePath;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || InvalidStatePath {
            input: s.to_owned(),
        };
        let (source, key) = s.split_once('.').ok_or_else(invalid)?;
        let source_ok = source
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && source.chars().all(is_source_char);
        let key_ok = key
            .split('.')
            .all(|seg| !seg.is_empty() && seg.chars().all(is_key_char));
        if !source_ok || !key_ok {
            return Err(invalid());
        }
        Ok(Self {
            raw: s.to_owned(),
            dot: source.len(),
        })
    }
}

impl TryFrom<String> for StatePath {
    type Error = InvalidStatePath;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<StatePath> for String {
    fn from(value: StatePath) -> Self {
        value.raw
    }
}

impl fmt::Display for StatePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

impl JsonSchema for StatePath {
    fn schema_name() -> Cow<'static, str> {
        "StatePath".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": STATE_PATH_PATTERN,
            "description": "Fully qualified state key `<source>.<key>`, e.g. `desk-pc.os` or `ha.sensor.co2`."
        })
    }
}

/// A state value as seen on the wire.
///
/// `Unknown` means the source cannot currently tell (for example the connector is offline).
/// It is deliberately distinct from `Known(false)` and `Known(null)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
pub enum StateValue {
    Known(serde_json::Value),
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn path_splits_source_at_first_dot() {
        let p: StatePath = "ha.sensor.co2".parse().unwrap();
        assert_eq!(p.source(), "ha");
        assert_eq!(p.key(), "sensor.co2");
    }

    #[test]
    fn path_accepts_simple_key() {
        let p: StatePath = "desk-pc.os".parse().unwrap();
        assert_eq!(p.source(), "desk-pc");
        assert_eq!(p.key(), "os");
    }

    #[test]
    fn path_rejects_malformed_input() {
        for bad in [
            "", "nodot", ".os", "pc.", "PC.os", "a..b", "a.b c", "a.b.", "-a.b", "a.b/c",
        ] {
            assert!(bad.parse::<StatePath>().is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn path_display_round_trips() {
        let p: StatePath = "obs.scene_list".parse().unwrap();
        assert_eq!(p.to_string(), "obs.scene_list");
    }

    #[test]
    fn path_serializes_as_plain_string() {
        let p: StatePath = "desk-pc.os".parse().unwrap();
        assert_eq!(serde_json::to_value(&p).unwrap(), json!("desk-pc.os"));
        let back: StatePath = serde_json::from_value(json!("desk-pc.os")).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn path_deserialize_rejects_invalid() {
        assert!(serde_json::from_value::<StatePath>(json!("nodot")).is_err());
    }

    #[test]
    fn unknown_is_distinct_from_false_and_null() {
        assert_ne!(StateValue::Unknown, StateValue::Known(json!(false)));
        assert_ne!(StateValue::Unknown, StateValue::Known(json!(null)));
    }

    #[test]
    fn state_value_wire_forms() {
        assert_eq!(
            serde_json::to_value(StateValue::Known(json!(true))).unwrap(),
            json!({ "status": "known", "value": true })
        );
        assert_eq!(
            serde_json::to_value(StateValue::Unknown).unwrap(),
            json!({ "status": "unknown" })
        );
        let v: StateValue =
            serde_json::from_value(json!({ "status": "known", "value": null })).unwrap();
        assert_eq!(v, StateValue::Known(json!(null)));
    }
}
