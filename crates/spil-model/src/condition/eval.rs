use std::collections::BTreeMap;

use serde_json::{Number, Value};
use spil_protocol::state::{StatePath, StateValue};

use super::{Condition, Leaf, Operator, Truth};

/// What a state source knows about one path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lookup<'a> {
    Value(&'a Value),
    /// The source exists but cannot currently tell.
    Unknown,
    /// Nothing is published under this path; treated as JSON `null`.
    Absent,
}

pub trait StateLookup {
    fn lookup(&self, path: &StatePath) -> Lookup<'_>;
}

impl StateLookup for BTreeMap<StatePath, StateValue> {
    fn lookup(&self, path: &StatePath) -> Lookup<'_> {
        match self.get(path) {
            Some(StateValue::Known(value)) => Lookup::Value(value),
            Some(StateValue::Unknown) => Lookup::Unknown,
            None => Lookup::Absent,
        }
    }
}

impl Condition {
    pub fn evaluate(&self, state: &(impl StateLookup + ?Sized)) -> Truth {
        match self {
            Self::All(items) => Truth::all(items.iter().map(|c| c.evaluate(state))),
            Self::Any(items) => Truth::any(items.iter().map(|c| c.evaluate(state))),
            Self::Not(inner) => !inner.evaluate(state),
            Self::Leaf(leaf) => leaf.evaluate(state),
        }
    }
}

impl Leaf {
    fn evaluate(&self, state: &(impl StateLookup + ?Sized)) -> Truth {
        let value = match state.lookup(&self.state) {
            Lookup::Unknown => return Truth::Unknown,
            Lookup::Value(value) => value,
            Lookup::Absent => &Value::Null,
        };
        Truth::from(match &self.op {
            Operator::Eq(expected) => json_eq(value, expected),
            Operator::Ne(expected) => !json_eq(value, expected),
            Operator::In(options) => options.iter().any(|option| json_eq(value, option)),
            Operator::Gt(bound) => compare(value, bound, |v, b| v > b),
            Operator::Lt(bound) => compare(value, bound, |v, b| v < b),
            Operator::Gte(bound) => compare(value, bound, |v, b| v >= b),
            Operator::Lte(bound) => compare(value, bound, |v, b| v <= b),
            Operator::Exists(expected) => !value.is_null() == *expected,
        })
    }
}

fn compare(value: &Value, bound: &Number, ordering: fn(f64, f64) -> bool) -> bool {
    match (value.as_f64(), bound.as_f64()) {
        (Some(v), Some(b)) => ordering(v, b),
        _ => false,
    }
}

fn numbers_equal(a: &Number, b: &Number) -> bool {
    match (a.as_i64(), b.as_i64()) {
        (Some(x), Some(y)) => x == y,
        _ => match (a.as_u64(), b.as_u64()) {
            (Some(x), Some(y)) => x == y,
            _ => a.as_f64() == b.as_f64(),
        },
    }
}

/// JSON equality where `1` and `1.0` are the same number, at any depth.
fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => numbers_equal(x, y),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| json_eq(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::condition::tests::cond;
    use serde_json::{Value, json};
    use spil_protocol::state::{StatePath, StateValue};
    use std::collections::BTreeMap;

    type States = BTreeMap<StatePath, StateValue>;

    fn states(entries: &[(&str, Option<Value>)]) -> States {
        entries
            .iter()
            .map(|(path, value)| {
                let sv = match value {
                    Some(v) => StateValue::Known(v.clone()),
                    None => StateValue::Unknown,
                };
                (path.parse().unwrap(), sv)
            })
            .collect()
    }

    fn eval(c: Value, s: &States) -> Truth {
        cond(c).evaluate(s)
    }

    #[test]
    fn map_lookup_distinguishes_value_unknown_absent() {
        let s = states(&[("a.k", Some(json!(1))), ("a.u", None)]);
        assert_eq!(s.lookup(&"a.k".parse().unwrap()), Lookup::Value(&json!(1)));
        assert_eq!(s.lookup(&"a.u".parse().unwrap()), Lookup::Unknown);
        assert_eq!(s.lookup(&"a.zzz".parse().unwrap()), Lookup::Absent);
    }

    #[test]
    fn eq_and_ne_on_known_values() {
        let s = states(&[("a.os", Some(json!("linux")))]);
        assert_eq!(
            eval(json!({"state": "a.os", "eq": "linux"}), &s),
            Truth::True
        );
        assert_eq!(
            eval(json!({"state": "a.os", "eq": "windows"}), &s),
            Truth::False
        );
        assert_eq!(
            eval(json!({"state": "a.os", "ne": "windows"}), &s),
            Truth::True
        );
        assert_eq!(
            eval(json!({"state": "a.os", "ne": "linux"}), &s),
            Truth::False
        );
    }

    #[test]
    fn numbers_compare_numerically_for_eq_ne_in() {
        let s = states(&[("a.n", Some(json!(1.0))), ("a.i", Some(json!(1)))]);
        assert_eq!(eval(json!({"state": "a.n", "eq": 1}), &s), Truth::True);
        assert_eq!(eval(json!({"state": "a.i", "eq": 1.0}), &s), Truth::True);
        assert_eq!(eval(json!({"state": "a.n", "ne": 1}), &s), Truth::False);
        assert_eq!(
            eval(json!({"state": "a.i", "in": [0, 1.0]}), &s),
            Truth::True
        );
        assert_eq!(
            eval(json!({"state": "a.i", "in": [2, 3]}), &s),
            Truth::False
        );
        assert_eq!(eval(json!({"state": "a.i", "eq": 1.5}), &s), Truth::False);
    }

    #[test]
    fn numeric_equality_does_not_confuse_types() {
        let s = states(&[
            ("a.s", Some(json!("1"))),
            ("a.b", Some(json!(true))),
            ("a.i", Some(json!(1))),
        ]);
        assert_eq!(eval(json!({"state": "a.s", "eq": 1}), &s), Truth::False);
        assert_eq!(eval(json!({"state": "a.b", "eq": 1}), &s), Truth::False);
        assert_eq!(eval(json!({"state": "a.i", "eq": true}), &s), Truth::False);
    }

    #[test]
    fn nested_values_compare_with_numeric_normalization() {
        let s = states(&[("a.l", Some(json!([1, {"x": 2.0}])))]);
        assert_eq!(
            eval(json!({"state": "a.l", "eq": [1.0, {"x": 2}]}), &s),
            Truth::True
        );
        assert_eq!(
            eval(json!({"state": "a.l", "eq": [1, {"x": 3}]}), &s),
            Truth::False
        );
        assert_eq!(eval(json!({"state": "a.l", "eq": [1]}), &s), Truth::False);
    }

    #[test]
    fn objects_must_have_the_same_keys_to_be_equal() {
        let s = states(&[("a.o", Some(json!({"x": 1, "y": 2})))]);
        assert_eq!(
            eval(json!({"state": "a.o", "eq": {"x": 1}}), &s),
            Truth::False
        );
        assert_eq!(
            eval(json!({"state": "a.o", "eq": {"x": 1, "y": 2, "z": 3}}), &s),
            Truth::False
        );
    }

    #[test]
    fn ordering_operators() {
        let s = states(&[("a.n", Some(json!(5)))]);
        for (op, operand, expected) in [
            ("gt", 4, true),
            ("gt", 5, false),
            ("gt", 6, false),
            ("gte", 5, true),
            ("gte", 6, false),
            ("gte", 4, true),
            ("lt", 6, true),
            ("lt", 5, false),
            ("lt", 4, false),
            ("lte", 5, true),
            ("lte", 4, false),
            ("lte", 6, true),
        ] {
            let got = eval(json!({"state": "a.n", op: operand}), &s);
            assert_eq!(got, Truth::from(expected), "5 {op} {operand}");
        }
    }

    #[test]
    fn ordering_on_non_numbers_is_false_even_for_negations() {
        let s = states(&[
            ("a.s", Some(json!("10"))),
            ("a.b", Some(json!(true))),
            ("a.nul", Some(Value::Null)),
        ]);
        for path in ["a.s", "a.b", "a.nul", "a.missing"] {
            for op in ["gt", "lt", "gte", "lte"] {
                assert_eq!(
                    eval(json!({"state": path, op: 0}), &s),
                    Truth::False,
                    "{path} {op}"
                );
            }
        }
    }

    #[test]
    fn exists_true_and_false() {
        let s = states(&[("a.k", Some(json!(0))), ("a.nul", Some(Value::Null))]);
        assert_eq!(
            eval(json!({"state": "a.k", "exists": true}), &s),
            Truth::True
        );
        assert_eq!(
            eval(json!({"state": "a.k", "exists": false}), &s),
            Truth::False
        );
        assert_eq!(
            eval(json!({"state": "a.missing", "exists": true}), &s),
            Truth::False
        );
        assert_eq!(
            eval(json!({"state": "a.missing", "exists": false}), &s),
            Truth::True
        );
        assert_eq!(
            eval(json!({"state": "a.nul", "exists": true}), &s),
            Truth::False
        );
    }

    #[test]
    fn absent_behaves_as_null() {
        let s = states(&[]);
        assert_eq!(eval(json!({"state": "a.x", "eq": null}), &s), Truth::True);
        assert_eq!(
            eval(json!({"state": "a.x", "eq": "linux"}), &s),
            Truth::False
        );
        assert_eq!(
            eval(json!({"state": "a.x", "ne": "linux"}), &s),
            Truth::True
        );
        assert_eq!(eval(json!({"state": "a.x", "ne": null}), &s), Truth::False);
        assert_eq!(
            eval(json!({"state": "a.x", "in": [null, 1]}), &s),
            Truth::True
        );
        assert_eq!(eval(json!({"state": "a.x", "in": [1]}), &s), Truth::False);
    }

    #[test]
    fn unknown_poisons_every_operator() {
        let s = states(&[("a.u", None)]);
        for leaf in [
            json!({"state": "a.u", "eq": 1}),
            json!({"state": "a.u", "ne": 1}),
            json!({"state": "a.u", "eq": null}),
            json!({"state": "a.u", "in": [1]}),
            json!({"state": "a.u", "gt": 1}),
            json!({"state": "a.u", "lt": 1}),
            json!({"state": "a.u", "gte": 1}),
            json!({"state": "a.u", "lte": 1}),
            json!({"state": "a.u", "exists": true}),
            json!({"state": "a.u", "exists": false}),
        ] {
            assert_eq!(eval(leaf.clone(), &s), Truth::Unknown, "{leaf}");
        }
    }

    #[test]
    fn combinators_use_three_valued_logic() {
        let s = states(&[
            ("a.t", Some(json!(true))),
            ("a.f", Some(json!(false))),
            ("a.u", None),
        ]);
        let t = json!({"state": "a.t", "eq": true});
        let f = json!({"state": "a.f", "eq": true});
        let u = json!({"state": "a.u", "eq": true});
        assert_eq!(eval(json!({"all": [t, u]}), &s), Truth::Unknown);
        assert_eq!(eval(json!({"all": [u, f]}), &s), Truth::False);
        assert_eq!(eval(json!({"any": [f, u]}), &s), Truth::Unknown);
        assert_eq!(eval(json!({"any": [u, t]}), &s), Truth::True);
        assert_eq!(eval(json!({"not": u}), &s), Truth::Unknown);
        assert_eq!(eval(json!({"not": f}), &s), Truth::True);
        assert_eq!(eval(json!({"all": []}), &s), Truth::True);
        assert_eq!(eval(json!({"any": []}), &s), Truth::False);
    }

    #[test]
    fn spec_example_under_several_states() {
        let c = json!({"all": [
            {"state": "desk-pc.os", "eq": "windows"},
            {"any": [
                {"state": "pc.focused_app", "eq": "cs2"},
                {"state": "obs.streaming", "eq": true}
            ]}
        ]});
        let hit = states(&[
            ("desk-pc.os", Some(json!("windows"))),
            ("pc.focused_app", Some(json!("cs2"))),
            ("obs.streaming", Some(json!(false))),
        ]);
        assert_eq!(eval(c.clone(), &hit), Truth::True);
        let miss = states(&[
            ("desk-pc.os", Some(json!("linux"))),
            ("pc.focused_app", None),
            ("obs.streaming", None),
        ]);
        assert_eq!(eval(c.clone(), &miss), Truth::False);
        let unknown = states(&[
            ("desk-pc.os", Some(json!("windows"))),
            ("pc.focused_app", Some(json!("code"))),
            ("obs.streaming", None),
        ]);
        assert_eq!(eval(c, &unknown), Truth::Unknown);
    }
}
