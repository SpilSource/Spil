use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use spil_protocol::state::StatePath;
use ts_rs::TS;

use crate::condition::{Lookup, StateLookup};

const PLACEHOLDER: &str = "—";

/// What a button shows: plain text, or text interleaved with live state values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(untagged)]
pub enum Label {
    Text(String),
    Parts(Vec<LabelPart>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(untagged)]
pub enum LabelPart {
    Text(String),
    State(StateRef),
}

/// `{ state: ha.sensor.co2 }` inside a label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct StateRef {
    pub state: StatePath,
}

impl Label {
    pub(crate) fn state_paths(&self) -> impl Iterator<Item = &StatePath> {
        let parts: &[LabelPart] = match self {
            Self::Text(_) => &[],
            Self::Parts(parts) => parts,
        };
        parts.iter().filter_map(|part| match part {
            LabelPart::State(value) => Some(&value.state),
            LabelPart::Text(_) => None,
        })
    }

    /// Renders the label; state that is unknown, absent or `null` shows as `—`.
    pub fn render(&self, state: &(impl StateLookup + ?Sized)) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Parts(parts) => parts.iter().fold(String::new(), |mut out, part| {
                match part {
                    LabelPart::Text(text) => out.push_str(text),
                    LabelPart::State(StateRef { state: path }) => match state.lookup(path) {
                        Lookup::Value(value) => out.push_str(&format_value(value)),
                        Lookup::Unknown | Lookup::Absent => out.push_str(PLACEHOLDER),
                    },
                }
                out
            }),
        }
    }
}

fn format_value(value: &Value) -> String {
    match value {
        Value::Null => PLACEHOLDER.to_owned(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
            _ => n.to_string(),
        },
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::condition::StateLookup;
    use serde_json::{Value, json};
    use spil_protocol::state::{StatePath, StateValue};
    use std::collections::BTreeMap;

    fn label(v: Value) -> Label {
        serde_json::from_value(v).unwrap()
    }

    fn states(entries: &[(&str, Option<Value>)]) -> BTreeMap<StatePath, StateValue> {
        entries
            .iter()
            .map(|(p, v)| {
                (
                    p.parse().unwrap(),
                    v.clone().map_or(StateValue::Unknown, StateValue::Known),
                )
            })
            .collect()
    }

    fn render(l: Value, s: &BTreeMap<StatePath, StateValue>) -> String {
        label(l).render(s as &dyn StateLookup)
    }

    #[test]
    fn parses_plain_and_structured_labels() {
        assert_eq!(label(json!("Airhorn")), Label::Text("Airhorn".into()));
        let l = label(json!([{"state": "ha.sensor.co2"}, " ppm"]));
        let Label::Parts(parts) = l else {
            panic!("not parts")
        };
        assert_eq!(parts.len(), 2);
        assert!(matches!(&parts[0], LabelPart::State(r) if r.state.as_str() == "ha.sensor.co2"));
        assert_eq!(parts[1], LabelPart::Text(" ppm".into()));
    }

    #[test]
    fn round_trips() {
        for v in [
            json!("Plain"),
            json!([{"state": "a.b"}, " x", "y"]),
            json!([]),
        ] {
            assert_eq!(serde_json::to_value(label(v.clone())).unwrap(), v);
        }
    }

    #[test]
    fn rejects_malformed_parts() {
        assert!(serde_json::from_value::<Label>(json!([{"state": "nodot"}])).is_err());
        assert!(serde_json::from_value::<Label>(json!([{"state": "a.b", "extra": 1}])).is_err());
        assert!(serde_json::from_value::<Label>(json!([5])).is_err());
        assert!(serde_json::from_value::<Label>(json!(5)).is_err());
    }

    #[test]
    fn plain_text_renders_verbatim() {
        assert_eq!(render(json!("Airhorn"), &states(&[])), "Airhorn");
    }

    #[test]
    fn strings_render_without_quotes() {
        let s = states(&[("a.os", Some(json!("linux")))]);
        assert_eq!(render(json!([{"state": "a.os"}, "!"]), &s), "linux!");
    }

    #[test]
    fn numbers_render_naturally() {
        let s = states(&[
            ("a.i", Some(json!(412))),
            ("a.neg", Some(json!(-3))),
            ("a.f", Some(json!(21.5))),
            ("a.whole", Some(json!(400.0))),
        ]);
        assert_eq!(render(json!([{"state": "a.i"}, " ppm"]), &s), "412 ppm");
        assert_eq!(render(json!([{"state": "a.neg"}]), &s), "-3");
        assert_eq!(render(json!([{"state": "a.f"}]), &s), "21.5");
        assert_eq!(render(json!([{"state": "a.whole"}]), &s), "400");
    }

    #[test]
    fn booleans_and_structures_render() {
        let s = states(&[("a.b", Some(json!(true))), ("a.l", Some(json!([1, "x"])))]);
        assert_eq!(render(json!([{"state": "a.b"}]), &s), "true");
        assert_eq!(render(json!([{"state": "a.l"}]), &s), r#"[1,"x"]"#);
    }

    #[test]
    fn unknown_absent_and_null_render_as_dash() {
        let s = states(&[("a.u", None), ("a.nul", Some(Value::Null))]);
        assert_eq!(render(json!([{"state": "a.u"}, " ppm"]), &s), "— ppm");
        assert_eq!(render(json!([{"state": "a.missing"}]), &s), "—");
        assert_eq!(render(json!([{"state": "a.nul"}]), &s), "—");
    }

    #[test]
    fn empty_parts_render_empty() {
        assert_eq!(render(json!([]), &states(&[])), "");
    }
}
