//! Connection handshake: `session.hello` → `welcome`.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::capabilities::Capabilities;
use crate::ids::NodeId;
use crate::version::ProtocolVersion;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Surface,
    Connector,
    Agent,
}

/// A secret that never appears in `Debug` output. It serializes as a plain string because it
/// has to cross the wire; keep it out of logs by logging the owning type's `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(transparent)]
#[schemars(with = "String")]
#[ts(type = "string")]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"[redacted]\"")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Credential {
    Bearer {
        token: SecretString,
    },
    /// Identity is taken from the TLS client certificate presented on the transport.
    ClientCertificate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Hello {
    pub role: Role,
    /// Free-form implementation kind, e.g. `web`, `obs`, `agent-linux`.
    pub kind: String,
    pub protocol_version: ProtocolVersion,
    pub node_version: String,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub credential: Option<Credential>,
}

/// Permissions granted to a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
pub enum Scope {
    #[serde(rename = "surface:press")]
    SurfacePress,
    #[serde(rename = "surface:edit")]
    SurfaceEdit,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "mcp:read")]
    McpRead,
    #[serde(rename = "mcp:execute")]
    McpExecute,
    #[serde(rename = "mcp:edit")]
    McpEdit,
    #[serde(rename = "admin")]
    Admin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Welcome {
    pub negotiated_version: ProtocolVersion,
    pub node_id: NodeId,
    pub scopes: Vec<Scope>,
    pub hub_id: String,
    pub hub_version: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::version::PROTOCOL_VERSION;
    use serde_json::json;

    #[test]
    fn scopes_serialize_exactly_as_specified() {
        let all = [
            (Scope::SurfacePress, "surface:press"),
            (Scope::SurfaceEdit, "surface:edit"),
            (Scope::Agent, "agent"),
            (Scope::McpRead, "mcp:read"),
            (Scope::McpExecute, "mcp:execute"),
            (Scope::McpEdit, "mcp:edit"),
            (Scope::Admin, "admin"),
        ];
        for (scope, wire) in all {
            assert_eq!(serde_json::to_value(scope).unwrap(), json!(wire));
            assert_eq!(serde_json::from_value::<Scope>(json!(wire)).unwrap(), scope);
        }
    }

    #[test]
    fn minimal_hello_fills_defaults() {
        let hello: Hello = serde_json::from_value(json!({
            "role": "surface",
            "kind": "web",
            "protocol_version": 1,
            "node_version": "0.1.0"
        }))
        .unwrap();
        assert_eq!(hello.role, Role::Surface);
        assert_eq!(hello.protocol_version, PROTOCOL_VERSION);
        assert_eq!(hello.capabilities, Capabilities::default());
        assert_eq!(hello.credential, None);
    }

    #[test]
    fn credential_wire_shapes() {
        let bearer = Credential::Bearer {
            token: SecretString::new("s3cret"),
        };
        assert_eq!(
            serde_json::to_value(&bearer).unwrap(),
            json!({"type": "bearer", "token": "s3cret"})
        );
        assert_eq!(
            serde_json::to_value(Credential::ClientCertificate).unwrap(),
            json!({"type": "client_certificate"})
        );
    }

    #[test]
    fn secret_is_redacted_in_debug_output() {
        let hello = Hello {
            role: Role::Agent,
            kind: "agent-linux".into(),
            protocol_version: PROTOCOL_VERSION,
            node_version: "0.1.0".into(),
            capabilities: Capabilities::default(),
            credential: Some(Credential::Bearer {
                token: SecretString::new("hunter2"),
            }),
        };
        let dbg = format!("{hello:?}");
        assert!(!dbg.contains("hunter2"), "{dbg}");
        assert!(dbg.contains("[redacted]"), "{dbg}");
    }

    #[test]
    fn welcome_wire_shape() {
        let welcome = Welcome {
            negotiated_version: PROTOCOL_VERSION,
            node_id: NodeId::new("n1"),
            scopes: vec![Scope::SurfacePress, Scope::Admin],
            hub_id: "hub".into(),
            hub_version: "0.1.0".into(),
        };
        assert_eq!(
            serde_json::to_value(&welcome).unwrap(),
            json!({
                "negotiated_version": 1,
                "node_id": "n1",
                "scopes": ["surface:press", "admin"],
                "hub_id": "hub",
                "hub_version": "0.1.0"
            })
        );
    }
}
