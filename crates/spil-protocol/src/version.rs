//! Protocol version negotiation.
//!
//! Every peer supports its own version `N` and `N-1`. Two peers can talk when their versions
//! differ by at most one, and they speak the lower of the two.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The protocol version implemented by this crate.
pub const PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion(1);

/// A protocol version. Versions start at 1; 0 is never valid, also on the wire.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(try_from = "u32", into = "u32")]
#[schemars(with = "u32")]
#[ts(type = "number")]
pub struct ProtocolVersion(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("protocol version 0 is invalid; versions start at 1")]
pub struct ZeroVersion;

impl ProtocolVersion {
    pub const fn new(value: u32) -> Result<Self, ZeroVersion> {
        if value == 0 {
            Err(ZeroVersion)
        } else {
            Ok(Self(value))
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

impl TryFrom<u32> for ProtocolVersion {
    type Error = ZeroVersion;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<ProtocolVersion> for u32 {
    fn from(value: ProtocolVersion) -> Self {
        value.0
    }
}

impl std::fmt::Display for ProtocolVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "no common protocol version: local {local}, remote {remote} (peers must be within one version)"
)]
pub struct VersionMismatch {
    pub local: ProtocolVersion,
    pub remote: ProtocolVersion,
}

/// Picks the version both peers will speak.
pub fn negotiate(
    local: ProtocolVersion,
    remote: ProtocolVersion,
) -> Result<ProtocolVersion, VersionMismatch> {
    if local.0.abs_diff(remote.0) <= 1 {
        Ok(local.min(remote))
    } else {
        Err(VersionMismatch { local, remote })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(n: u32) -> ProtocolVersion {
        ProtocolVersion::new(n).unwrap()
    }

    #[test]
    fn equal_versions_negotiate_to_themselves() {
        assert_eq!(negotiate(v(3), v(3)), Ok(v(3)));
    }

    #[test]
    fn adjacent_versions_negotiate_to_the_lower_in_both_directions() {
        assert_eq!(negotiate(v(4), v(3)), Ok(v(3)));
        assert_eq!(negotiate(v(3), v(4)), Ok(v(3)));
    }

    #[test]
    fn distant_versions_are_rejected_in_both_directions() {
        assert_eq!(
            negotiate(v(5), v(3)),
            Err(VersionMismatch {
                local: v(5),
                remote: v(3)
            })
        );
        assert_eq!(
            negotiate(v(3), v(5)),
            Err(VersionMismatch {
                local: v(3),
                remote: v(5)
            })
        );
    }

    #[test]
    fn mismatch_error_names_both_versions() {
        let msg = negotiate(v(1), v(9)).unwrap_err().to_string();
        assert!(msg.contains("local 1") && msg.contains("remote 9"), "{msg}");
    }

    #[test]
    fn zero_is_never_valid() {
        assert_eq!(ProtocolVersion::new(0), Err(ZeroVersion));
        assert!(serde_json::from_value::<ProtocolVersion>(serde_json::json!(0)).is_err());
        assert_eq!(
            serde_json::from_value::<ProtocolVersion>(serde_json::json!(2)).unwrap(),
            v(2)
        );
        assert_eq!(serde_json::to_value(v(2)).unwrap(), serde_json::json!(2));
    }

    #[test]
    fn current_version_is_one() {
        assert_eq!(PROTOCOL_VERSION.get(), 1);
    }
}
