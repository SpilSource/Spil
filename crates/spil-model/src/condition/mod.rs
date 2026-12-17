//! Structured conditions for `when`, `active_when` and `available_when`.
//!
//! The YAML shape is a plain map, never a string DSL:
//! `{all: [..]}`, `{any: [..]}`, `{not: {..}}` or a leaf `{state: <path>, <operator>: <operand>}`.
//!
//! The wire format is hand-written (see `wire`) so every malformed condition gets a specific
//! message, while JSON Schema and TypeScript come from the mirror type in `shape`.

mod error;
mod eval;
mod shape;
mod truth;
mod wire;

use schemars::JsonSchema;
use serde_json::{Number, Value};
use spil_protocol::state::StatePath;
use ts_rs::TS;

pub use error::ConditionError;
pub use eval::{Lookup, StateLookup};
pub use truth::Truth;

/// A boolean-ish expression over state, evaluated with three-valued logic.
#[derive(Debug, Clone, PartialEq, JsonSchema, TS)]
#[schemars(with = "shape::ConditionShape")]
#[ts(as = "shape::ConditionShape")]
pub enum Condition {
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Not(Box<Condition>),
    Leaf(Leaf),
}

/// `{state: <path>, <operator>: <operand>}`.
#[derive(Debug, Clone, PartialEq)]
pub struct Leaf {
    pub state: StatePath,
    pub op: Operator,
}

/// Comparison applied to one state value. Operands are validated when parsed.
#[derive(Debug, Clone, PartialEq)]
pub enum Operator {
    Eq(Value),
    Ne(Value),
    In(Vec<Value>),
    Gt(Number),
    Lt(Number),
    Gte(Number),
    Lte(Number),
    Exists(bool),
}

/// Operator keys in canonical order.
pub(crate) const OPERATORS: [&str; 8] = ["eq", "ne", "in", "gt", "lt", "gte", "lte", "exists"];

impl Operator {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Eq(_) => "eq",
            Self::Ne(_) => "ne",
            Self::In(_) => "in",
            Self::Gt(_) => "gt",
            Self::Lt(_) => "lt",
            Self::Gte(_) => "gte",
            Self::Lte(_) => "lte",
            Self::Exists(_) => "exists",
        }
    }
}

impl Condition {
    /// Every state path the condition reads, depth first, left to right, duplicates included.
    pub fn state_paths(&self) -> impl Iterator<Item = &StatePath> {
        StatePaths { stack: vec![self] }
    }
}

struct StatePaths<'a> {
    stack: Vec<&'a Condition>,
}

impl<'a> Iterator for StatePaths<'a> {
    type Item = &'a StatePath;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(condition) = self.stack.pop() {
            match condition {
                Condition::Leaf(leaf) => return Some(&leaf.state),
                Condition::All(items) | Condition::Any(items) => {
                    self.stack.extend(items.iter().rev());
                }
                Condition::Not(inner) => self.stack.push(inner),
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use spil_protocol::state::{StatePath, StateValue};
    use std::collections::BTreeMap;

    pub(crate) fn cond(v: Value) -> Condition {
        serde_json::from_value(v).unwrap()
    }

    fn err(v: Value) -> String {
        serde_json::from_value::<Condition>(v)
            .unwrap_err()
            .to_string()
    }

    // ---- parsing ----

    #[test]
    fn parses_the_spec_example() {
        let c = cond(json!({"all": [
            {"state": "desk-pc.os", "eq": "windows"},
            {"any": [
                {"state": "pc.focused_app", "eq": "cs2"},
                {"state": "obs.streaming", "eq": true}
            ]}
        ]}));
        let Condition::All(items) = &c else {
            panic!("not all: {c:?}")
        };
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[1], Condition::Any(inner) if inner.len() == 2));
    }

    #[test]
    fn parses_every_operator() {
        let cases = [
            (json!({"state": "a.b", "eq": 1}), Operator::Eq(json!(1))),
            (
                json!({"state": "a.b", "ne": null}),
                Operator::Ne(Value::Null),
            ),
            (
                json!({"state": "a.b", "in": ["x", 2]}),
                Operator::In(vec![json!("x"), json!(2)]),
            ),
            (
                json!({"state": "a.b", "gt": 1.5}),
                Operator::Gt(serde_json::Number::from_f64(1.5).unwrap()),
            ),
            (json!({"state": "a.b", "lt": 2}), Operator::Lt(2.into())),
            (json!({"state": "a.b", "gte": 3}), Operator::Gte(3.into())),
            (json!({"state": "a.b", "lte": 4}), Operator::Lte(4.into())),
            (
                json!({"state": "a.b", "exists": false}),
                Operator::Exists(false),
            ),
        ];
        for (input, op) in cases {
            let Condition::Leaf(leaf) = cond(input.clone()) else {
                panic!("{input}")
            };
            assert_eq!(leaf.op, op, "{input}");
            assert_eq!(leaf.state.as_str(), "a.b");
        }
    }

    #[test]
    fn parses_not() {
        let c = cond(json!({"not": {"state": "a.b", "eq": 1}}));
        assert!(matches!(c, Condition::Not(_)));
    }

    #[test]
    fn serialization_round_trips() {
        for v in [
            json!({"all": []}),
            json!({"any": [{"state": "a.b", "gt": 5}]}),
            json!({"not": {"state": "a.b", "in": [1, "x"]}}),
            json!({"state": "ha.sensor.co2", "exists": true}),
            json!({"all": [{"not": {"any": [{"state": "a.b", "eq": null}]}}]}),
        ] {
            assert_eq!(serde_json::to_value(cond(v.clone())).unwrap(), v);
        }
    }

    #[test]
    fn integers_keep_their_spelling() {
        let out = serde_json::to_string(&cond(json!({"state": "a.b", "gt": 5}))).unwrap();
        assert_eq!(out, r#"{"state":"a.b","gt":5}"#);
    }

    #[test]
    fn rejects_empty_condition() {
        assert!(err(json!({})).contains("condition needs one of `all`, `any`, `not` or `state`"));
    }

    #[test]
    fn rejects_leaf_without_operator() {
        assert!(err(json!({"state": "a.b"})).contains(
            "leaf on `a.b` needs exactly one operator (eq, ne, in, gt, lt, gte, lte, exists)"
        ));
    }

    #[test]
    fn rejects_leaf_with_several_operators() {
        let e = err(json!({"state": "a.b", "gt": 1, "eq": 2}));
        assert!(
            e.contains("leaf on `a.b` has several operators (eq, gt); use exactly one"),
            "{e}"
        );
    }

    #[test]
    fn rejects_operator_without_state() {
        assert!(err(json!({"eq": 1})).contains("operator `eq` needs a `state`"));
    }

    #[test]
    fn rejects_mixing_combinators_and_leaf_keys() {
        assert!(
            err(json!({"all": [], "state": "a.b"}))
                .contains("`all` cannot be combined with `state` or an operator")
        );
        assert!(
            err(json!({"not": {"state": "a.b", "eq": 1}, "eq": 1}))
                .contains("`not` cannot be combined with `state` or an operator")
        );
        assert!(
            err(json!({"all": [], "any": []}))
                .contains("only one of `all`, `any`, `not` is allowed per condition")
        );
    }

    #[test]
    fn rejects_unknown_keys() {
        let e = err(json!({"state": "a.b", "eq": 1, "foo": 2}));
        assert!(e.contains("unknown field `foo`, expected one of"), "{e}");
    }

    #[test]
    fn rejects_mistyped_operands() {
        assert!(err(json!({"state": "a.b", "in": "x"})).contains("`in` needs an array"));
        for op in ["gt", "lt", "gte", "lte"] {
            assert!(
                err(json!({"state": "a.b", op: "5"})).contains(&format!("`{op}` needs a number")),
                "{op}"
            );
            assert!(
                err(json!({"state": "a.b", op: null})).contains(&format!("`{op}` needs a number")),
                "{op}"
            );
        }
        assert!(err(json!({"state": "a.b", "exists": 1})).contains("`exists` needs a boolean"));
    }

    #[test]
    fn rejects_bad_state_paths_and_bad_children() {
        assert!(err(json!({"state": "nodot", "eq": 1})).contains("invalid state path"));
        assert!(err(json!({"all": 5})).contains("invalid type"));
        assert!(err(json!({"all": [{"state": "a.b"}]})).contains("needs exactly one operator"));
    }

    #[test]
    fn rejects_duplicate_keys() {
        let e = serde_json::from_str::<Condition>(r#"{"state":"a.b","eq":1,"eq":2}"#)
            .unwrap_err()
            .to_string();
        assert!(e.contains("duplicate field `eq`"), "{e}");
    }

    // ---- state_paths ----

    #[test]
    fn state_paths_walks_depth_first_in_order() {
        let c = cond(json!({"all": [
            {"state": "a.one", "eq": 1},
            {"not": {"any": [{"state": "b.two", "eq": 1}, {"state": "a.one", "exists": true}]}},
            {"state": "c.three", "eq": 1}
        ]}));
        let paths: Vec<&str> = c.state_paths().map(StatePath::as_str).collect();
        assert_eq!(paths, ["a.one", "b.two", "a.one", "c.three"]);
    }

    #[test]
    fn state_paths_of_empty_combinator_is_empty() {
        assert_eq!(cond(json!({"all": []})).state_paths().count(), 0);
    }

    // ---- schema / ts ----

    #[test]
    fn schema_lists_every_shape() {
        let schema = serde_json::to_value(schemars::schema_for!(Condition)).unwrap();
        let text = schema.to_string();
        for key in [
            "\"all\"",
            "\"any\"",
            "\"not\"",
            "\"state\"",
            "\"eq\"",
            "\"ne\"",
            "\"in\"",
            "\"gt\"",
            "\"lt\"",
            "\"gte\"",
            "\"lte\"",
            "\"exists\"",
        ] {
            assert!(text.contains(key), "schema lacks {key}: {text}");
        }
    }

    #[test]
    fn typescript_type_is_named_condition_and_recursive() {
        use ts_rs::TS;
        let cfg = ts_rs::Config::default();
        assert_eq!(Condition::name(&cfg), "Condition");
        let decl = Condition::decl(&cfg);
        assert!(decl.starts_with("type Condition ="), "{decl}");
        assert!(decl.contains("all: Array<Condition>"), "{decl}");
        assert!(!decl.contains("any,") && !decl.contains(": any"), "{decl}");
    }

    #[allow(dead_code)]
    fn _types(_: BTreeMap<StatePath, StateValue>) {}
}
