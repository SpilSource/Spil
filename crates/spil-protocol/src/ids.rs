//! Opaque string identifiers used across the protocol.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, TS)]
        #[serde(transparent)]
        #[ts(type = "string")]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::new(value)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }
    };
}

pub(crate) use string_id;

string_id!(
    /// Identity the hub assigns to a connected node (surface, connector or agent).
    NodeId
);
string_id!(
    /// Identifies one independently sequenced state stream, typically one per source.
    StreamId
);
string_id!(
    /// Identifies a surface, unique within the hub.
    SurfaceId
);
string_id!(
    /// Identifies a control, unique within its surface.
    ControlId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_serialize_as_bare_strings() {
        let id = ControlId::new("btn-1");
        assert_eq!(
            serde_json::to_value(&id).unwrap(),
            serde_json::json!("btn-1")
        );
        let back: ControlId = serde_json::from_value(serde_json::json!("btn-1")).unwrap();
        assert_eq!(back, id);
    }
}
