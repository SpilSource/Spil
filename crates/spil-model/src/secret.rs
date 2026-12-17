use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::id::SecretName;

/// `{ secret: ha_token }`: names a hub-side secret. Secret values never appear in config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct SecretRef {
    pub secret: SecretName,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_a_secret_reference() {
        let r: SecretRef = serde_json::from_value(json!({"secret": "ha_token"})).unwrap();
        assert_eq!(r.secret.as_str(), "ha_token");
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({"secret": "ha_token"})
        );
    }

    #[test]
    fn rejects_bad_names_and_extra_keys() {
        assert!(serde_json::from_value::<SecretRef>(json!({"secret": "Bad Name"})).is_err());
        assert!(serde_json::from_value::<SecretRef>(json!({"secret": "a", "value": "x"})).is_err());
        assert!(serde_json::from_value::<SecretRef>(json!({})).is_err());
    }

    #[test]
    fn schema_is_a_closed_object() {
        let schema = serde_json::to_value(schemars::schema_for!(SecretRef)).unwrap();
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], json!(["secret"]));
    }
}
