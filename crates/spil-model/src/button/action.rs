use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::de::value::MapAccessDeserializer;
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use ts_rs::TS;

use crate::asset::AssetKind;
use crate::id::{ConnectorId, PageId};

/// Spil-specific parameter metadata for an action's schema. Asset values in
/// config are authored as `AssetRef`s and resolved to hashes before invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActionParam {
    Asset { kind: AssetKind },
}

/// Calls an action on a connector. `params` is validated against the connector's schema later.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Invoke {
    pub connector: ConnectorId,
    pub action: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<String, Value>>")]
    pub params: BTreeMap<String, Value>,
}

/// One step of a button press.
///
/// Written as `{connector, action, params?}`, `{delay_ms}`, `{navigate: <page>}`, or the bare
/// strings `back` and `home`.
#[derive(Debug, Clone, PartialEq, JsonSchema, TS)]
#[schemars(with = "ActionStepShape")]
#[ts(as = "ActionStepShape")]
pub enum ActionStep {
    Invoke(Invoke),
    Delay { delay_ms: u32 },
    Navigate { navigate: PageId },
    Back,
    Home,
}

fn keyword_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "enum": ["back", "home"] })
}

/// Mirror of the wire shape, used only to derive the JSON Schema and TypeScript types.
#[derive(JsonSchema, TS)]
#[serde(untagged, deny_unknown_fields)]
#[schemars(rename = "ActionStep")]
#[ts(rename = "ActionStep")]
#[allow(dead_code, unreachable_pub)]
pub(super) enum ActionStepShape {
    Keyword(
        #[schemars(schema_with = "keyword_schema")]
        #[ts(type = "\"back\" | \"home\"")]
        String,
    ),
    Invoke {
        connector: ConnectorId,
        action: String,
        #[serde(default)]
        #[ts(optional, as = "Option<BTreeMap<String, Value>>")]
        params: BTreeMap<String, Value>,
    },
    Delay {
        delay_ms: u32,
    },
    Navigate {
        navigate: PageId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum ActionStepError {
    #[error("unknown navigation `{0}`, expected `back` or `home`")]
    UnknownKeyword(String),
    #[error("action step needs `connector` and `action`, `delay_ms` or `navigate`")]
    Empty,
    #[error("action step must be exactly one of an invocation, `delay_ms` or `navigate`")]
    Mixed,
    #[error("`connector` needs an `action`")]
    MissingAction,
    #[error("`action` needs a `connector`")]
    MissingConnector,
    #[error("`params` needs a `connector` and an `action`")]
    OrphanParams,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    connector: Option<ConnectorId>,
    action: Option<String>,
    params: Option<BTreeMap<String, Value>>,
    delay_ms: Option<u32>,
    navigate: Option<PageId>,
}

impl RawStep {
    fn into_step(self) -> Result<ActionStep, ActionStepError> {
        let is_invocation =
            self.connector.is_some() || self.action.is_some() || self.params.is_some();
        let families = [
            is_invocation,
            self.delay_ms.is_some(),
            self.navigate.is_some(),
        ];
        match families.into_iter().filter(|present| *present).count() {
            0 => return Err(ActionStepError::Empty),
            1 => {}
            _ => return Err(ActionStepError::Mixed),
        }
        if let Some(delay_ms) = self.delay_ms {
            return Ok(ActionStep::Delay { delay_ms });
        }
        if let Some(navigate) = self.navigate {
            return Ok(ActionStep::Navigate { navigate });
        }
        match (self.connector, self.action) {
            (Some(connector), Some(action)) => Ok(ActionStep::Invoke(Invoke {
                connector,
                action,
                params: self.params.unwrap_or_default(),
            })),
            (Some(_), None) => Err(ActionStepError::MissingAction),
            (None, Some(_)) => Err(ActionStepError::MissingConnector),
            (None, None) => Err(ActionStepError::OrphanParams),
        }
    }
}

struct ActionStepVisitor;

impl<'de> Visitor<'de> for ActionStepVisitor {
    type Value = ActionStep;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an action step: `back`, `home`, or a map")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        match v {
            "back" => Ok(ActionStep::Back),
            "home" => Ok(ActionStep::Home),
            other => Err(E::custom(ActionStepError::UnknownKeyword(other.to_owned()))),
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        RawStep::deserialize(MapAccessDeserializer::new(map))?
            .into_step()
            .map_err(de::Error::custom)
    }
}

impl<'de> Deserialize<'de> for ActionStep {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ActionStepVisitor)
    }
}

impl Serialize for ActionStep {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Invoke(invoke) => invoke.serialize(serializer),
            Self::Delay { delay_ms } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("delay_ms", delay_ms)?;
                map.end()
            }
            Self::Navigate { navigate } => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("navigate", navigate)?;
                map.end()
            }
            Self::Back => serializer.serialize_str("back"),
            Self::Home => serializer.serialize_str("home"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn asset_param_declarations_require_a_known_kind() {
        let sound = ActionParam::Asset {
            kind: AssetKind::Sound,
        };
        let descriptor = json!({"type": "asset", "kind": "sound"});
        assert_eq!(serde_json::to_value(sound).unwrap(), descriptor);
        assert_eq!(
            serde_json::from_value::<ActionParam>(descriptor).unwrap(),
            sound
        );
        for invalid in [
            json!({"type": "asset"}),
            json!({"type": "asset", "kind": "script"}),
            json!({"type": "asset", "kind": "icon", "path": "assets/one.png"}),
        ] {
            assert!(serde_json::from_value::<ActionParam>(invalid).is_err());
        }
    }

    fn step(v: Value) -> ActionStep {
        serde_json::from_value(v).unwrap()
    }

    fn err(v: Value) -> String {
        serde_json::from_value::<ActionStep>(v)
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn parses_an_invocation() {
        let s = step(
            json!({"connector": "desk-pc", "action": "audio.play", "params": {"route": "both"}}),
        );
        let ActionStep::Invoke(i) = s else {
            panic!("not invoke")
        };
        assert_eq!(i.connector.as_str(), "desk-pc");
        assert_eq!(i.action, "audio.play");
        assert_eq!(i.params["route"], json!("both"));
    }

    #[test]
    fn params_are_optional_and_omitted_when_empty() {
        let s = step(json!({"connector": "obs", "action": "scene.set"}));
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            json!({"connector": "obs", "action": "scene.set"})
        );
    }

    #[test]
    fn parses_delay_navigate_and_keywords() {
        assert_eq!(
            step(json!({"delay_ms": 250})),
            ActionStep::Delay { delay_ms: 250 }
        );
        assert_eq!(
            step(json!({"navigate": "main"})),
            ActionStep::Navigate {
                navigate: "main".parse().unwrap()
            }
        );
        assert_eq!(step(json!("back")), ActionStep::Back);
        assert_eq!(step(json!("home")), ActionStep::Home);
    }

    #[test]
    fn every_shape_round_trips() {
        for v in [
            json!({"connector": "a", "action": "b.c", "params": {"x": {"secret": "tok"}, "n": 1}}),
            json!({"delay_ms": 0}),
            json!({"navigate": "p"}),
            json!("back"),
            json!("home"),
        ] {
            assert_eq!(serde_json::to_value(step(v.clone())).unwrap(), v);
        }
    }

    #[test]
    fn rejects_unknown_keywords() {
        let e = err(json!("forward"));
        assert!(
            e.contains("unknown navigation `forward`, expected `back` or `home`"),
            "{e}"
        );
    }

    #[test]
    fn rejects_empty_and_mixed_steps() {
        assert!(
            err(json!({}))
                .contains("action step needs `connector` and `action`, `delay_ms` or `navigate`")
        );
        assert!(
            err(json!({"connector": "a", "action": "b", "delay_ms": 5})).contains(
                "action step must be exactly one of an invocation, `delay_ms` or `navigate`"
            )
        );
        assert!(err(json!({"delay_ms": 5, "navigate": "p"})).contains(
            "action step must be exactly one of an invocation, `delay_ms` or `navigate`"
        ));
    }

    #[test]
    fn rejects_half_invocations() {
        assert!(err(json!({"connector": "a"})).contains("`connector` needs an `action`"));
        assert!(err(json!({"action": "b"})).contains("`action` needs a `connector`"));
        assert!(
            err(json!({"params": {}})).contains("`params` needs a `connector` and an `action`")
        );
    }

    #[test]
    fn rejects_unknown_keys_bad_ids_and_wrong_types() {
        assert!(
            err(json!({"connector": "a", "action": "b", "oops": 1}))
                .contains("unknown field `oops`")
        );
        assert!(err(json!({"navigate": "Bad Id"})).contains("invalid id"));
        assert!(err(json!({"delay_ms": -1})).contains("invalid value"));
        assert!(err(json!(5)).contains("invalid type"));
    }

    #[test]
    fn works_from_yaml() {
        let steps: Vec<ActionStep> = serde_saphyr::from_str(
            "- { connector: desk-pc, action: audio.play, params: { route: both } }\n- { delay_ms: 100 }\n- { navigate: games }\n- back\n- home\n",
        )
        .unwrap();
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[3], ActionStep::Back);
    }

    #[test]
    fn schema_and_typescript_cover_every_shape() {
        use ts_rs::TS;
        let schema = serde_json::to_value(schemars::schema_for!(ActionStep))
            .unwrap()
            .to_string();
        for key in [
            "connector",
            "action",
            "params",
            "delay_ms",
            "navigate",
            "back",
            "home",
        ] {
            assert!(schema.contains(key), "schema lacks {key}: {schema}");
        }
        let decl = ActionStep::decl(&ts_rs::Config::default());
        assert!(decl.starts_with("type ActionStep ="), "{decl}");
        assert!(
            decl.contains("\"back\"") && decl.contains("delay_ms: number"),
            "{decl}"
        );
    }
}
