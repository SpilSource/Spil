//! Validated identifier newtypes.
//!
//! An id is one or more lowercase segments joined by `.`. Dots exist so templates can
//! namespace what they import (`tpl.<name>.<id>`).

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Regex equivalent of the id grammar, published in the JSON Schema.
pub const ID_PATTERN: &str = r"^[a-z0-9][a-z0-9_-]*(\.[a-z0-9][a-z0-9_-]*)*$";

/// Longest accepted id, in characters.
pub const ID_MAX_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid id {input:?}: {reason}")]
pub struct InvalidId {
    input: String,
    reason: &'static str,
}

fn check(input: &str) -> Result<(), &'static str> {
    const GRAMMAR: &str = "expected lowercase segments `[a-z0-9][a-z0-9_-]*` joined by `.`";
    if input.len() > ID_MAX_LEN {
        return Err("longer than 128 characters");
    }
    let segment_ok = |segment: &str| {
        let mut chars = segment.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    };
    if input.split('.').all(segment_ok) {
        Ok(())
    } else {
        Err(GRAMMAR)
    }
}

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
        #[serde(try_from = "String", into = "String")]
        #[ts(type = "string")]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Result<Self, InvalidId> {
                let input = value.into();
                match check(&input) {
                    Ok(()) => Ok(Self(input)),
                    Err(reason) => Err(InvalidId { input, reason }),
                }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = InvalidId;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl FromStr for $name {
            type Err = InvalidId;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::new(s)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({
                    "type": "string",
                    "pattern": ID_PATTERN,
                    "maxLength": ID_MAX_LEN,
                })
            }
        }
    };
}

define_id!(
    /// Identifies a [`Button`](crate::button::Button).
    ButtonId
);
define_id!(
    /// Identifies a [`Page`](crate::page::Page).
    PageId
);
define_id!(
    /// Identifies a [`Profile`](crate::page::Profile).
    ProfileId
);
define_id!(
    /// Identifies a [`Context`](crate::page::Context).
    ContextId
);
define_id!(
    /// Identifies a connector instance that executes actions.
    ConnectorId
);
define_id!(
    /// Identifies a [`MachineGroup`](crate::page::MachineGroup).
    MachineGroupId
);
define_id!(
    /// Name of a hub-side secret; config only ever holds this name, never the value.
    SecretName
);
define_id!(
    /// Name of a built-in icon.
    GlyphName
);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepts_plain_and_dotted_ids() {
        for ok in [
            "airhorn",
            "desk-pc",
            "a_b",
            "0abc",
            "tpl.my-template.mute",
            "a.b.c",
        ] {
            assert!(ButtonId::new(ok).is_ok(), "rejected {ok:?}");
        }
    }

    #[test]
    fn rejects_malformed_ids() {
        for bad in [
            "", "Airhorn", "-a", "_a", ".a", "a.", "a..b", "a b", "a/b", "ä", "a.-b", "a:b",
        ] {
            assert!(ButtonId::new(bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn length_limit_is_128() {
        assert!(PageId::new("a".repeat(128)).is_ok());
        let err = PageId::new("a".repeat(129)).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!(
                "invalid id {:?}: longer than 128 characters",
                "a".repeat(129)
            )
        );
    }

    #[test]
    fn error_message_names_the_grammar() {
        let err = ButtonId::new("Bad Id").unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid id \"Bad Id\": expected lowercase segments `[a-z0-9][a-z0-9_-]*` joined by `.`"
        );
    }

    #[test]
    fn serde_round_trips_as_string() {
        let id: ButtonId = serde_json::from_value(json!("tpl.x.mute")).unwrap();
        assert_eq!(id.as_str(), "tpl.x.mute");
        assert_eq!(serde_json::to_value(&id).unwrap(), json!("tpl.x.mute"));
    }

    #[test]
    fn deserialize_validates() {
        let err = serde_json::from_value::<ProfileId>(json!("Nope")).unwrap_err();
        assert!(err.to_string().contains("invalid id"), "{err}");
    }

    #[test]
    fn ids_work_as_map_keys() {
        let m: std::collections::BTreeMap<ButtonId, u8> =
            serde_json::from_value(json!({"a": 1, "b.c": 2})).unwrap();
        assert_eq!(m.len(), 2);
        assert!(
            serde_json::from_value::<std::collections::BTreeMap<ButtonId, u8>>(json!({"A": 1}))
                .is_err()
        );
    }

    #[test]
    fn display_and_from_str() {
        let id: ContextId = "gaming".parse().unwrap();
        assert_eq!(id.to_string(), "gaming");
    }

    #[test]
    fn schema_has_pattern_and_max_length() {
        let schema = serde_json::to_value(schemars::schema_for!(ButtonId)).unwrap();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["pattern"], ID_PATTERN);
        assert_eq!(schema["maxLength"], 128);
    }

    #[test]
    fn typescript_type_is_string() {
        use ts_rs::TS;
        assert_eq!(ButtonId::inline(&ts_rs::Config::default()), "string");
    }

    #[test]
    fn distinct_types_do_not_mix() {
        let _page: PageId = PageId::new("x").unwrap();
        let _secret: SecretName = SecretName::new("ha_token").unwrap();
        let _glyph: GlyphName = GlyphName::new("mic-off").unwrap();
    }
}
