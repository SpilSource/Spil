//! Mirror of the wire shape, used only to derive the JSON Schema and TypeScript types.

use schemars::JsonSchema;
use serde_json::Value;
use spil_protocol::state::StatePath;
use ts_rs::TS;

use super::Condition;

#[derive(JsonSchema, TS)]
#[serde(untagged, deny_unknown_fields)]
#[schemars(rename = "Condition")]
#[ts(rename = "Condition")]
#[allow(dead_code, unreachable_pub)]
pub(super) enum ConditionShape {
    All { all: Vec<Condition> },
    Any { any: Vec<Condition> },
    Not { not: Box<Condition> },
    Eq { state: StatePath, eq: Value },
    Ne { state: StatePath, ne: Value },
    In { state: StatePath, r#in: Vec<Value> },
    Gt { state: StatePath, gt: f64 },
    Lt { state: StatePath, lt: f64 },
    Gte { state: StatePath, gte: f64 },
    Lte { state: StatePath, lte: f64 },
    Exists { state: StatePath, exists: bool },
}
