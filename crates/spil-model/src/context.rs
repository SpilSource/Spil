use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::condition::Condition;
use crate::id::{ContextId, ProfileId};

const DEFAULT_DEBOUNCE_MS: u32 = 1500;

fn default_debounce_ms() -> u32 {
    DEFAULT_DEBOUNCE_MS
}

fn is_default_debounce(ms: &u32) -> bool {
    *ms == DEFAULT_DEBOUNCE_MS
}

/// Selects `profile` while `when` holds; the highest `priority` among matching contexts wins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub id: ContextId,
    /// Free-form note; takes the place of YAML comments, which the UI does not preserve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes: Option<String>,
    pub profile: ProfileId,
    pub when: Condition,
    #[serde(default, skip_serializing_if = "is_zero")]
    #[ts(optional, as = "Option<i32>")]
    pub priority: i32,
    /// How long the condition must stay stable before the profile switches.
    #[serde(
        default = "default_debounce_ms",
        skip_serializing_if = "is_default_debounce"
    )]
    #[schemars(default = "default_debounce_ms")]
    #[ts(optional, as = "Option<u32>")]
    pub debounce_ms: u32,
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn applies_defaults() {
        let c: Context = serde_json::from_value(json!({
            "id": "gaming", "profile": "gaming", "when": {"state": "pc.focused_app", "eq": "cs2"}
        }))
        .unwrap();
        assert_eq!(c.priority, 0);
        assert_eq!(c.debounce_ms, 1500);
        assert_eq!(
            serde_json::to_value(&c).unwrap(),
            json!({"id": "gaming", "profile": "gaming", "when": {"state": "pc.focused_app", "eq": "cs2"}})
        );
    }

    #[test]
    fn keeps_explicit_values_and_allows_negative_priority() {
        let c: Context = serde_json::from_value(json!({
            "id": "a", "profile": "p", "when": {"state": "a.b", "exists": true}, "priority": -5, "debounce_ms": 0
        }))
        .unwrap();
        assert_eq!((c.priority, c.debounce_ms), (-5, 0));
        let back = serde_json::to_value(&c).unwrap();
        assert_eq!(back["priority"], json!(-5));
        assert_eq!(back["debounce_ms"], json!(0));
    }

    #[test]
    fn rejects_missing_when_and_unknown_fields() {
        assert!(serde_json::from_value::<Context>(json!({"id": "a", "profile": "p"})).is_err());
        assert!(
            serde_json::from_value::<Context>(
                json!({"id": "a", "profile": "p", "when": {"state": "a.b", "exists": true}, "x": 1})
            )
            .is_err()
        );
    }
}
