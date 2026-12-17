//! What a connector, agent or surface offers to the hub.
//!
//! Large catalogs (Home Assistant) do not have to be listed up front: set
//! [`CatalogInfo::searchable`] and serve them through `catalog.search`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::surface::SurfaceDecl;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Capabilities {
    #[serde(default)]
    pub actions: Vec<ActionDecl>,
    #[serde(default)]
    pub state: Vec<StateKeyDecl>,
    #[serde(default)]
    pub events: Vec<EventDecl>,
    #[serde(default)]
    pub surfaces: Vec<SurfaceDecl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub catalog: Option<CatalogInfo>,
}

/// How much damage an action can do; the hub uses it for confirmation and permission policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum SideEffect {
    None,
    Local,
    Shell,
    Input,
    Network,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ActionDecl {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    /// JSON Schema describing the action's params.
    pub params_schema: Value,
    pub side_effect: SideEffect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct StateKeyDecl {
    /// Connector-relative key; may contain dots (`sensor.co2`).
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    pub ty: StateType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StateType {
    Bool,
    Number {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        min: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        max: Option<f64>,
    },
    String,
    Enum {
        values: Vec<String>,
    },
    /// Reference to an entity, optionally restricted to one domain (e.g. `light`).
    Entity {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        domain: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct EventDecl {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    pub payload_schema: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct CatalogInfo {
    /// Whether `catalog.search` is served for this node.
    pub searchable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub total: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum CatalogKind {
    Actions,
    State,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct CatalogQuery {
    pub query: String,
    pub kind: CatalogKind,
    /// Opaque cursor from a previous [`CatalogPage::next_cursor`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cursor: Option<String>,
    pub limit: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct CatalogPage {
    #[serde(default)]
    pub actions: Vec<ActionDecl>,
    #[serde(default)]
    pub state: Vec<StateKeyDecl>,
    /// Absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_cursor: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_capabilities_deserialize_from_empty_object() {
        let caps: Capabilities = serde_json::from_value(json!({})).unwrap();
        assert_eq!(caps, Capabilities::default());
    }

    #[test]
    fn state_type_wire_shapes() {
        let cases = [
            (StateType::Bool, json!({"type": "bool"})),
            (StateType::String, json!({"type": "string"})),
            (
                StateType::Number {
                    unit: Some("%".into()),
                    min: Some(0.0),
                    max: None,
                },
                json!({"type": "number", "unit": "%", "min": 0.0}),
            ),
            (
                StateType::Enum {
                    values: vec!["on".into(), "off".into()],
                },
                json!({"type": "enum", "values": ["on", "off"]}),
            ),
            (
                StateType::Entity {
                    domain: Some("light".into()),
                },
                json!({"type": "entity", "domain": "light"}),
            ),
            (
                StateType::Entity { domain: None },
                json!({"type": "entity"}),
            ),
        ];
        for (ty, wire) in cases {
            assert_eq!(serde_json::to_value(&ty).unwrap(), wire);
            assert_eq!(serde_json::from_value::<StateType>(wire).unwrap(), ty);
        }
    }

    #[test]
    fn number_state_type_accepts_bare_tag() {
        let ty: StateType = serde_json::from_value(json!({"type": "number"})).unwrap();
        assert_eq!(
            ty,
            StateType::Number {
                unit: None,
                min: None,
                max: None
            }
        );
    }

    #[test]
    fn action_decl_wire_shape_and_dotted_state_keys() {
        let caps = Capabilities {
            actions: vec![ActionDecl {
                id: "scene.switch".into(),
                title: "Switch scene".into(),
                description: None,
                params_schema: json!({"type": "object", "properties": {"scene": {"type": "string"}}}),
                side_effect: SideEffect::Network,
            }],
            state: vec![StateKeyDecl {
                key: "sensor.co2".into(),
                title: None,
                ty: StateType::Bool,
            }],
            catalog: Some(CatalogInfo {
                searchable: true,
                total: Some(4000),
            }),
            ..Capabilities::default()
        };
        let wire = serde_json::to_value(&caps).unwrap();
        assert_eq!(wire["actions"][0]["side_effect"], json!("network"));
        assert_eq!(
            wire["state"][0],
            json!({"key": "sensor.co2", "ty": {"type": "bool"}})
        );
        assert_eq!(wire["catalog"], json!({"searchable": true, "total": 4000}));
        assert_eq!(serde_json::from_value::<Capabilities>(wire).unwrap(), caps);
    }

    #[test]
    fn side_effect_classes_are_lowercase() {
        for (class, wire) in [
            (SideEffect::None, "none"),
            (SideEffect::Local, "local"),
            (SideEffect::Shell, "shell"),
            (SideEffect::Input, "input"),
            (SideEffect::Network, "network"),
        ] {
            assert_eq!(serde_json::to_value(class).unwrap(), json!(wire));
        }
    }

    #[test]
    fn catalog_query_and_last_page_shapes() {
        let q = CatalogQuery {
            query: "kitchen".into(),
            kind: CatalogKind::State,
            cursor: None,
            limit: 50,
        };
        assert_eq!(
            serde_json::to_value(&q).unwrap(),
            json!({"query": "kitchen", "kind": "state", "limit": 50})
        );
        let last: CatalogPage = serde_json::from_value(json!({"state": []})).unwrap();
        assert_eq!(last.next_cursor, None);
        assert!(last.actions.is_empty());
    }
}
