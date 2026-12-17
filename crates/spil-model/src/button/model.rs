use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{ActionStep, Icon, Label};
use crate::condition::Condition;
use crate::id::ButtonId;

/// What happens when a press arrives while an earlier press is still running.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum PressPolicy {
    Queue,
    #[default]
    Ignore,
    Restart,
    Cancel,
}

impl PressPolicy {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Replaces a button's actions while `when` holds, e.g. per-OS behaviour of one logical button.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub when: Condition,
    pub actions: Vec<ActionStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub id: ButtonId,
    /// Free-form note; takes the place of YAML comments, which the UI does not preserve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<Label>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub icon: Option<Icon>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<ActionStep>>")]
    pub actions: Vec<ActionStep>,
    #[serde(default, skip_serializing_if = "PressPolicy::is_default")]
    #[ts(optional, as = "Option<PressPolicy>")]
    pub press_policy: PressPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub active_when: Option<Condition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub available_when: Option<Condition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Variant>>")]
    pub variants: Vec<Variant>,
}

impl Button {
    /// The button's own steps followed by those of every variant.
    pub fn all_steps(&self) -> impl Iterator<Item = &ActionStep> {
        self.actions.iter().chain(
            self.variants
                .iter()
                .flat_map(|variant| variant.actions.iter()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn button(v: Value) -> Button {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn minimal_button_has_defaults_and_serializes_minimally() {
        let b = button(json!({"id": "airhorn"}));
        assert_eq!(b.press_policy, PressPolicy::Ignore);
        assert!(b.actions.is_empty() && b.variants.is_empty());
        assert!(b.label.is_none() && b.icon.is_none() && b.notes.is_none());
        assert_eq!(serde_json::to_value(&b).unwrap(), json!({"id": "airhorn"}));
    }

    #[test]
    fn parses_the_full_spec_shape() {
        let v = json!({
            "id": "airhorn",
            "notes": "loud",
            "label": ["Hi ", {"state": "a.b"}],
            "icon": {"path": "assets/icons/horn.png"},
            "actions": [
                {"connector": "desk-pc", "action": "audio.play", "params": {"route": "both"}},
                {"delay_ms": 100},
                "home"
            ],
            "press_policy": "restart",
            "active_when": {"state": "a.b", "eq": 1},
            "available_when": {"state": "desk-pc.online", "eq": true},
            "variants": [{"when": {"state": "desk-pc.os", "eq": "linux"}, "actions": [{"navigate": "x"}]}]
        });
        let b = button(v.clone());
        assert_eq!(b.press_policy, PressPolicy::Restart);
        assert_eq!(b.actions.len(), 3);
        assert_eq!(b.variants[0].actions.len(), 1);
        assert_eq!(serde_json::to_value(&b).unwrap(), v);
    }

    #[test]
    fn press_policies() {
        for (s, p) in [
            ("queue", PressPolicy::Queue),
            ("ignore", PressPolicy::Ignore),
            ("restart", PressPolicy::Restart),
            ("cancel", PressPolicy::Cancel),
        ] {
            assert_eq!(
                button(json!({"id": "a", "press_policy": s})).press_policy,
                p
            );
        }
        assert!(
            serde_json::from_value::<Button>(json!({"id": "a", "press_policy": "spam"})).is_err()
        );
    }

    #[test]
    fn default_policy_is_not_serialized_but_others_are() {
        let mut b = button(json!({"id": "a"}));
        b.press_policy = PressPolicy::Queue;
        assert_eq!(
            serde_json::to_value(&b).unwrap(),
            json!({"id": "a", "press_policy": "queue"})
        );
    }

    #[test]
    fn typos_are_rejected() {
        assert!(serde_json::from_value::<Button>(json!({"id": "a", "action": []})).is_err());
        assert!(serde_json::from_value::<Button>(json!({"id": "a", "variants": [{"when": {"state": "a.b", "eq": 1}, "actions": [], "x": 1}]})).is_err());
        assert!(
            serde_json::from_value::<Button>(json!({"id": "a", "variants": [{"actions": []}]}))
                .is_err()
        );
        assert!(serde_json::from_value::<Button>(json!({})).is_err());
    }

    #[test]
    fn every_action_step_includes_variants() {
        let b = button(json!({
            "id": "a",
            "actions": ["home"],
            "variants": [{"when": {"state": "a.b", "eq": 1}, "actions": ["back", {"delay_ms": 1}]}]
        }));
        assert_eq!(b.all_steps().count(), 3);
    }

    #[test]
    fn from_yaml() {
        let b: Button = serde_saphyr::from_str(
            "id: x\nlabel: [ { state: ha.sensor.co2 }, \" ppm\" ]\nactions:\n  - back\n",
        )
        .unwrap();
        assert_eq!(b.actions, vec![ActionStep::Back]);
    }

    #[test]
    fn schema_includes_the_required_properties() {
        let schema = serde_json::to_value(schemars::schema_for!(Button)).unwrap();
        let props = schema["properties"].as_object().unwrap();
        for key in [
            "id",
            "notes",
            "label",
            "icon",
            "actions",
            "press_policy",
            "active_when",
            "available_when",
            "variants",
        ] {
            assert!(props.contains_key(key), "{key}");
        }
        assert_eq!(schema["required"], json!(["id"]));
        assert_eq!(schema["additionalProperties"], false);
    }
}
