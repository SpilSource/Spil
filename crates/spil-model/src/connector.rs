//! Hub connector instances. Credentials are references into the hub's secret store.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddrV4;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::Value;
use ts_rs::TS;
use url::Url;

use crate::button::Invoke;
use crate::id::ConnectorId;
use crate::secret::SecretRef;

const SEGMENT: &str = "^[a-z0-9][a-z0-9_-]*$";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Connector {
    HomeAssistant {
        #[schemars(extend("pattern" = SEGMENT))]
        id: ConnectorId,
        /// Absolute ws(s) endpoint without userinfo, query or fragment.
        #[schemars(url)]
        url: String,
        token: SecretRef,
    },
    Webhook {
        #[schemars(extend("pattern" = SEGMENT))]
        id: ConnectorId,
        /// Absolute http(s) endpoint without userinfo, query or fragment.
        #[schemars(url)]
        url: String,
        /// Secret references permitted in requests to this endpoint.
        #[serde(
            default,
            skip_serializing_if = "Vec::is_empty",
            deserialize_with = "read_secrets"
        )]
        #[ts(optional, as = "Option<Vec<SecretRef>>")]
        #[schemars(extend("uniqueItems" = true))]
        secrets: Vec<SecretRef>,
    },
    WakeOnLan {
        #[schemars(extend("pattern" = SEGMENT))]
        id: ConnectorId,
        members: BTreeMap<String, WakeTarget>,
    },
    External {
        #[schemars(extend("pattern" = SEGMENT))]
        id: ConnectorId,
        token: SecretRef,
    },
}

// Drafts may be logged before URL validation.
impl std::fmt::Debug for Connector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connector")
            .field("id", self.id())
            .finish_non_exhaustive()
    }
}

fn read_secrets<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<SecretRef>, D::Error> {
    Vec::deserialize(de)
        .map_err(|_| de::Error::custom("expected a list of {secret: name} references"))
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectorError {
    #[error("connector id must be a single segment")]
    DottedId,
    #[error("connector id conflicts with a machine, group or built-in connector")]
    ReservedId,
    #[error("expected an absolute {0} URL without credentials, query or fragment")]
    Endpoint(&'static str),
    #[error("duplicate webhook secret reference")]
    DuplicateSecret,
    #[error("webhook credentials must use an allowed {{secret: name}} reference")]
    SecretNotAllowed,
    #[error("wake members must have nonempty names")]
    EmptyMember,
    #[error("expected a wake member with a six-octet colon-separated MAC")]
    Mac,
    #[error("expected an IPv4 wake destination with a nonzero UDP port")]
    Destination,
    #[error("expected a configured wake member")]
    UnknownMember,
}

impl Connector {
    pub fn id(&self) -> &ConnectorId {
        match self {
            Self::HomeAssistant { id, .. }
            | Self::Webhook { id, .. }
            | Self::WakeOnLan { id, .. }
            | Self::External { id, .. } => id,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), ConnectorError> {
        if self.id().as_str().contains('.') {
            return Err(ConnectorError::DottedId);
        }
        match self {
            Self::HomeAssistant { url, .. } => endpoint(url, ["ws", "wss"], "ws(s)"),
            Self::Webhook { url, secrets, .. } => {
                endpoint(url, ["http", "https"], "http(s)")?;
                let mut names = BTreeSet::new();
                if secrets.iter().any(|r| !names.insert(&r.secret)) {
                    return Err(ConnectorError::DuplicateSecret);
                }
                Ok(())
            }
            Self::WakeOnLan { members, .. } => {
                for (member, target) in members {
                    if member.trim().is_empty() {
                        return Err(ConnectorError::EmptyMember);
                    }
                    target.validate()?;
                }
                Ok(())
            }
            Self::External { .. } => Ok(()),
        }
    }

    pub(crate) fn validate_call(&self, call: &Invoke) -> Result<(), ConnectorError> {
        match self {
            Self::Webhook { secrets, .. } => {
                for (key, value) in &call.params {
                    if !allowed(key, value, secrets) {
                        return Err(ConnectorError::SecretNotAllowed);
                    }
                }
            }
            Self::WakeOnLan { members, .. } => {
                call.params
                    .get("member")
                    .and_then(Value::as_str)
                    .and_then(|id| members.get(id))
                    .ok_or(ConnectorError::UnknownMember)?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn endpoint(raw: &str, schemes: [&str; 2], expected: &'static str) -> Result<(), ConnectorError> {
    let invalid = ConnectorError::Endpoint(expected);
    // URL parsing normalizes missing slashes, empty userinfo and whitespace.
    // Reject those spellings as the runtime receives the original string.
    let Some((_, rest)) = raw.split_once("://") else {
        return Err(invalid);
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty()
        || authority.contains('@')
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(invalid);
    }
    let Ok(url) = Url::parse(raw) else {
        return Err(invalid);
    };
    if !schemes.contains(&url.scheme())
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid);
    }
    Ok(())
}

fn allowed(key: &str, value: &Value, secrets: &[SecretRef]) -> bool {
    if let Some(object) = value.as_object()
        && let Some(name) = object.get("secret")
    {
        return object.len() == 1
            && name
                .as_str()
                .is_some_and(|s| secrets.iter().any(|r| r.secret.as_str() == s));
    }
    let field = key.to_ascii_lowercase().replace('_', "-");
    if matches!(
        field.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "password"
            | "token"
            | "apikey"
            | "api-key"
            | "x-api-key"
            | "secret"
    ) || field.ends_with("-token")
        || field.ends_with("-secret")
    {
        return false;
    }
    match value {
        Value::Array(values) => values.iter().all(|v| allowed("", v, secrets)),
        Value::Object(object) => object.iter().all(|(k, v)| allowed(k, v, secrets)),
        _ => true,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct WakeTarget {
    #[schemars(regex(pattern = r"^([0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}$"))]
    pub mac: String,
    /// IPv4 address and UDP port, e.g. `192.168.1.255:9`.
    pub destination: String,
}

impl WakeTarget {
    fn validate(&self) -> Result<(), ConnectorError> {
        if self.mac.len() != 17
            || !self
                .mac
                .split(':')
                .all(|octet| octet.len() == 2 && octet.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(ConnectorError::Mac);
        }
        if !self
            .destination
            .parse::<SocketAddrV4>()
            .is_ok_and(|addr| addr.port() != 0)
        {
            return Err(ConnectorError::Destination);
        }
        Ok(())
    }
}
