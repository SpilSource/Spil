use std::collections::BTreeMap;

use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use spil_protocol::{ActionDecl, ActionInvoke, SideEffect};
use tokio_tungstenite::tungstenite::Message;

const ACTION: &str = "call_service";
const MAX_BYTES: usize = 64 * 1024;

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CallService {
    #[schemars(length(max = 255), regex(pattern = "^[a-z0-9_]+$"))]
    domain: String,
    #[schemars(length(max = 255), regex(pattern = "^[a-z0-9_]+$"))]
    service: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Target")]
    target: Option<Target>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    service_data: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Target {
    #[schemars(length(max = 255), regex(pattern = r"^[a-z0-9_]+\.[a-z0-9_]+$"))]
    entity_id: String,
}

/// Home Assistant actions advertised by this connector.
pub fn actions() -> Vec<ActionDecl> {
    vec![ActionDecl {
        id: ACTION.into(),
        title: "Call Home Assistant service".into(),
        description: Some(
            "Call domain.service with an optional entity target and service data.".into(),
        ),
        params_schema: schema_for!(CallService).to_value(),
        side_effect: SideEffect::Network,
    }]
}

fn name(value: &str) -> bool {
    (1..=255).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(super) fn entity_id(value: &str) -> bool {
    value.len() <= 255
        && value
            .split_once('.')
            .is_some_and(|(a, b)| name(a) && name(b))
}

pub(super) fn command(id: u64, call: ActionInvoke) -> Option<Message> {
    // Serde accepts positional structs too. Only accept the advertised object shapes.
    if call.action != ACTION
        || !call.params.is_object()
        || call.params.get("target").is_some_and(|t| !t.is_object())
    {
        return None;
    }
    let params: CallService = serde_json::from_value(call.params).ok()?;
    if !name(&params.domain)
        || !name(&params.service)
        || params
            .target
            .as_ref()
            .is_some_and(|t| !entity_id(&t.entity_id))
    {
        return None;
    }
    #[derive(Serialize)]
    struct Command {
        id: u64,
        #[serde(rename = "type")]
        kind: &'static str,
        #[serde(flatten)]
        params: CallService,
    }
    let text = serde_json::to_string(&Command {
        id,
        kind: ACTION,
        params,
    })
    .ok()?;
    (text.len() <= MAX_BYTES).then(|| Message::text(text))
}
