use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use spil_model::config::Config;
use ts_rs::TS;

/// A JSON Pointer into the model. An absent side means addition or removal;
/// a present `null` is an actual JSON value, e.g. in connector parameters.
#[derive(Serialize, Deserialize, TS, Debug, Clone, PartialEq)]
pub struct Change {
    pub path: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[ts(optional)]
    pub before: Option<Value>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[ts(optional)]
    pub after: Option<Value>,
}

fn present<'de, D: Deserializer<'de>>(de: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(de).map(Some)
}

/// Compare by ID even for the first addition or last removal of a collection.
/// Within an object compare fields recursively and ordered lists by index.
pub fn diff(before: &Config, after: &Config) -> Vec<Change> {
    // Invalid drafts can contain literal credentials in URLs or action parameters.
    // Surface the validation errors first, before exposing any of those values.
    if before.validate_connectors().is_err() || after.validate_connectors().is_err() {
        return Vec::new();
    }
    let mut changes = Vec::new();
    let before = json!(before);
    let after = json!(after);
    let empty = json!({});
    for kind in [
        "app_aliases",
        "buttons",
        "connectors",
        "contexts",
        "machines",
        "pages",
        "profiles",
        "surfaces",
        "template_locks",
        "templates",
    ] {
        compare(
            format!("/{kind}"),
            Some(before.get(kind).unwrap_or(&empty)),
            Some(after.get(kind).unwrap_or(&empty)),
            &mut changes,
        );
    }
    changes
}

fn compare(path: String, before: Option<&Value>, after: Option<&Value>, changes: &mut Vec<Change>) {
    match (before, after) {
        (Some(Value::Object(a)), Some(Value::Object(b))) => {
            for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
                let part = key.replace('~', "~0").replace('/', "~1");
                compare(format!("{path}/{part}"), a.get(key), b.get(key), changes);
            }
        }
        (Some(Value::Array(a)), Some(Value::Array(b))) => {
            for i in 0..a.len().max(b.len()) {
                compare(format!("{path}/{i}"), a.get(i), b.get(i), changes);
            }
        }
        _ if before != after => changes.push(Change {
            path,
            before: before.cloned(),
            after: after.cloned(),
        }),
        _ => {}
    }
}
