use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use spil_protocol::state::StatePath;

use super::{Condition, ConditionError, Leaf, OPERATORS, Operator};

const KEYS: &[&str] = &[
    "all", "any", "not", "state", "eq", "ne", "in", "gt", "lt", "gte", "lte", "exists",
];

#[derive(Default)]
struct Fields {
    all: Option<Vec<Condition>>,
    any: Option<Vec<Condition>>,
    not: Option<Box<Condition>>,
    state: Option<StatePath>,
    operators: Vec<(&'static str, Value)>,
}

impl Fields {
    fn build(self) -> Result<Condition, ConditionError> {
        let Self {
            all,
            any,
            not,
            state,
            mut operators,
        } = self;
        let present = [all.is_some(), any.is_some(), not.is_some()];
        let combinator = match present.into_iter().filter(|p| *p).count() {
            0 => None,
            1 => Some(()),
            _ => return Err(ConditionError::MultipleCombinators),
        };
        operators.sort_by_key(|(name, _)| OPERATORS.iter().position(|op| op == name));
        if combinator.is_some() {
            if state.is_some() || !operators.is_empty() {
                let name = match (&all, &any) {
                    (Some(_), _) => "all",
                    (_, Some(_)) => "any",
                    _ => "not",
                };
                return Err(ConditionError::MixedKeys(name));
            }
            return Ok(match (all, any, not) {
                (Some(items), ..) => Condition::All(items),
                (_, Some(items), _) => Condition::Any(items),
                (_, _, Some(inner)) => Condition::Not(inner),
                (None, None, None) => return Err(ConditionError::Empty),
            });
        }
        let Some(state) = state else {
            return Err(match operators.first() {
                Some((name, _)) => ConditionError::OperatorWithoutState(name),
                None => ConditionError::Empty,
            });
        };
        let names: Vec<_> = operators.iter().map(|(name, _)| *name).collect();
        let mut operators = operators.into_iter();
        let (Some((name, value)), None) = (operators.next(), operators.next()) else {
            return Err(if names.is_empty() {
                ConditionError::NoOperator(state.to_string())
            } else {
                ConditionError::SeveralOperators {
                    state: state.to_string(),
                    operators: names.join(", "),
                }
            });
        };
        Ok(Condition::Leaf(Leaf {
            state,
            op: Operator::from_parts(name, value)?,
        }))
    }
}

impl Operator {
    fn from_parts(name: &'static str, value: Value) -> Result<Self, ConditionError> {
        let number = |value: Value| match value {
            Value::Number(n) => Ok(n),
            _ => Err(ConditionError::NotANumber(name)),
        };
        Ok(match name {
            "eq" => Self::Eq(value),
            "ne" => Self::Ne(value),
            "in" => match value {
                Value::Array(items) => Self::In(items),
                _ => return Err(ConditionError::InNotArray),
            },
            "gt" => Self::Gt(number(value)?),
            "lt" => Self::Lt(number(value)?),
            "gte" => Self::Gte(number(value)?),
            "lte" => Self::Lte(number(value)?),
            _ => match value {
                Value::Bool(b) => Self::Exists(b),
                _ => return Err(ConditionError::ExistsNotBool),
            },
        })
    }
}

struct ConditionVisitor;

impl<'de> Visitor<'de> for ConditionVisitor {
    type Value = Condition;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a condition map: `all`, `any`, `not` or a `state` leaf")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = Fields::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "all" => set(&mut fields.all, "all", &mut map)?,
                "any" => set(&mut fields.any, "any", &mut map)?,
                "not" => set(&mut fields.not, "not", &mut map)?,
                "state" => set(&mut fields.state, "state", &mut map)?,
                other => {
                    let Some(name) = OPERATORS.iter().find(|op| **op == other) else {
                        return Err(de::Error::unknown_field(other, KEYS));
                    };
                    if fields.operators.iter().any(|(n, _)| n == name) {
                        return Err(de::Error::duplicate_field(name));
                    }
                    fields.operators.push((name, map.next_value()?));
                }
            }
        }
        fields.build().map_err(de::Error::custom)
    }
}

fn set<'de, T: Deserialize<'de>, A: MapAccess<'de>>(
    slot: &mut Option<T>,
    name: &'static str,
    map: &mut A,
) -> Result<(), A::Error> {
    if slot.is_some() {
        return Err(de::Error::duplicate_field(name));
    }
    *slot = Some(map.next_value()?);
    Ok(())
}

impl<'de> Deserialize<'de> for Condition {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ConditionVisitor)
    }
}

impl Serialize for Condition {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(match self {
            Self::Leaf(_) => 2,
            _ => 1,
        }))?;
        match self {
            Self::All(items) => map.serialize_entry("all", items)?,
            Self::Any(items) => map.serialize_entry("any", items)?,
            Self::Not(inner) => map.serialize_entry("not", inner)?,
            Self::Leaf(Leaf { state, op }) => {
                map.serialize_entry("state", state)?;
                match op {
                    Operator::Eq(v) | Operator::Ne(v) => map.serialize_entry(op.name(), v)?,
                    Operator::In(items) => map.serialize_entry("in", items)?,
                    Operator::Gt(n) | Operator::Lt(n) | Operator::Gte(n) | Operator::Lte(n) => {
                        map.serialize_entry(op.name(), n)?;
                    }
                    Operator::Exists(b) => map.serialize_entry("exists", b)?,
                }
            }
        }
        map.end()
    }
}
