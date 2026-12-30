use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Number, Value};
use spil_protocol::state::StatePath;
use ts_rs::TS;

use super::MAX_ENTRIES;
use crate::asset::AssetRef;

const MAX_TEXT: usize = 4096;

/// A missing default makes the input required. No coercion or untyped object inputs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum TemplateInput {
    String {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "String", length(max = MAX_TEXT))]
        #[ts(optional)]
        default: Option<String>,
    },
    Number {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "f64")]
        #[ts(optional, as = "Option<f64>")]
        min: Option<Number>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "f64")]
        #[ts(optional, as = "Option<f64>")]
        max: Option<Number>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "f64")]
        #[ts(optional, as = "Option<f64>")]
        default: Option<Number>,
    },
    Bool {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "bool")]
        #[ts(optional)]
        default: Option<bool>,
    },
    Enum {
        #[schemars(length(min = 1, max = MAX_ENTRIES), extend("uniqueItems" = true))]
        values: Vec<String>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "String", length(min = 1, max = MAX_TEXT))]
        #[ts(optional)]
        default: Option<String>,
    },
    State {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "StatePath")]
        #[ts(optional)]
        default: Option<StatePath>,
    },
    Entity {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "String", length(max = 253), regex(pattern = "^[a-z0-9_]+$"))]
        #[ts(optional)]
        domain: Option<String>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(
            with = "String",
            length(max = 255),
            regex(pattern = r"^[a-z0-9_]+\.[a-z0-9_]+$")
        )]
        #[ts(optional)]
        default: Option<String>,
    },
    Asset {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        #[schemars(with = "AssetRef")]
        #[ts(optional)]
        default: Option<AssetRef>,
    },
}

// Keep absent distinct from null and avoid echoing malformed defaults (e.g. URLs).
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d)
        .map(Some)
        .map_err(|_| de::Error::custom("invalid template input field"))
}

impl std::fmt::Debug for TemplateInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TemplateInput").finish_non_exhaustive()
    }
}

fn entity_part(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

// Round the float toward the appropriate integer boundary instead of losing
// precision by converting a potentially >53-bit integer to f64.
fn less(a: &Number, b: &Number) -> bool {
    match (a.as_i128(), b.as_i128()) {
        (Some(a), Some(b)) => a < b,
        (Some(a), None) => b.as_f64().is_some_and(|b| a < b.ceil() as i128),
        (None, Some(b)) => a.as_f64().is_some_and(|a| (a.floor() as i128) < b),
        (None, None) => a.as_f64() < b.as_f64(),
    }
}

impl TemplateInput {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Number {
                min: Some(min),
                max: Some(max),
                ..
            } if less(max, min) => {
                return Err("minimum exceeds maximum");
            }
            Self::Enum { values, .. } => {
                let mut seen = BTreeSet::new();
                if !(1..=MAX_ENTRIES).contains(&values.len())
                    || values
                        .iter()
                        .any(|s| s.len() > MAX_TEXT || s.trim().is_empty() || !seen.insert(s))
                {
                    return Err(
                        "expected 1–256 distinct, nonblank enum choices up to 4096 bytes each",
                    );
                }
            }
            Self::Entity {
                domain: Some(domain),
                ..
            } if domain.len() > 253 || !entity_part(domain) => {
                return Err("invalid entity domain");
            }
            _ => {}
        }
        if let Some(value) = self.default_value() {
            self.checked(&value)?;
        }
        Ok(())
    }

    pub(super) fn default_value(&self) -> Option<Value> {
        match self {
            Self::String { default }
            | Self::Enum { default, .. }
            | Self::Entity { default, .. } => default.clone().map(Value::String),
            Self::Number { default, .. } => default.clone().map(Value::Number),
            Self::Bool { default } => default.map(Value::Bool),
            Self::State { default } => default.as_ref().map(|path| Value::String(path.to_string())),
            Self::Asset { default } => serde_json::to_value(default.as_ref()?).ok(),
        }
    }

    pub(super) fn checked(&self, value: &Value) -> Result<Value, &'static str> {
        let text = value.as_str().filter(|s| s.len() <= MAX_TEXT);
        match self {
            Self::String { .. } if text.is_none() => return Err("expected text up to 4096 bytes"),
            Self::Bool { .. } if !value.is_boolean() => return Err("expected a boolean"),
            Self::Number { min, max, .. } => {
                let n = value.as_number().ok_or("expected a number")?;
                if min.as_ref().is_some_and(|min| less(n, min))
                    || max.as_ref().is_some_and(|max| less(max, n))
                {
                    return Err("number outside inclusive bounds");
                }
            }
            Self::Enum { values, .. } if !text.is_some_and(|s| values.iter().any(|v| v == s)) => {
                return Err("expected one of the declared choices");
            }
            Self::State { .. } if !text.is_some_and(|s| s.parse::<StatePath>().is_ok()) => {
                return Err("expected a fully qualified state path");
            }
            Self::Entity { domain, .. } => {
                let (d, id) = text
                    .filter(|s| s.len() <= 255)
                    .and_then(|s| s.split_once('.'))
                    .ok_or("expected domain.object_id")?;
                if !entity_part(d) || !entity_part(id) || domain.as_ref().is_some_and(|v| v != d) {
                    return Err("expected an entity in the declared domain");
                }
            }
            Self::Asset { .. } => {
                let asset =
                    AssetRef::deserialize(value).map_err(|_| "expected an asset reference")?;
                if !matches!(asset, AssetRef::Hash { .. }) {
                    return Err("select a SHA-256 asset already on the hub");
                }
                return serde_json::to_value(asset).map_err(|_| "invalid asset reference");
            }
            _ => {}
        }
        Ok(value.clone())
    }
}
