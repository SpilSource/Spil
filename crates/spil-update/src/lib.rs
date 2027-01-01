//! Ed25519 signatures cover a versioned, unambiguous representation independent of JSON layout.
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::prelude::{BASE64_STANDARD, Engine};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

pub const MAX_SIZE: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePolicy {
    Auto,
    #[default]
    Notify,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateOffer {
    pub policy: UpdatePolicy,
    pub release: Option<SignedRelease>,
    pub approved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Kind {
    Agent,
    Hub,
    Image,
    Package,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SignedRelease {
    pub version: String,
    pub target: String,
    pub kind: Kind,
    pub sha256: String,
    #[ts(type = "number")]
    pub size: u64,
    pub signature: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("no valid release verification key configured")]
    Key,
    #[error("invalid release metadata")]
    Metadata,
    #[error("invalid release signature")]
    Signature,
    #[error("artifact does not match release")]
    Artifact,
}

impl std::fmt::Debug for SignedRelease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignedRelease")
            .field("kind", &self.kind)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

fn decode_key(key: &str) -> Result<[u8; 32], Error> {
    let bytes: [u8; 32] = BASE64_STANDARD
        .decode(key)
        .map_err(|_| Error::Key)?
        .try_into()
        .map_err(|_| Error::Key)?;
    if bytes == [0; 32] {
        return Err(Error::Key);
    }
    Ok(bytes)
}

pub fn public_key() -> Result<&'static str, Error> {
    let key = option_env!("SPIL_UPDATE_PUBLIC_KEY").ok_or(Error::Key)?;
    decode_key(key)?;
    Ok(key)
}

pub fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut value = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(value, "{b:02x}");
    }
    value
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Hub => "hub",
            Self::Image => "image",
            Self::Package => "package",
        }
    }
}

impl SignedRelease {
    pub fn message(&self) -> Result<String, Error> {
        if self.version.len() > 128
            || Version::parse(&self.version).is_err()
            || !(1..=64).contains(&self.target.len())
            || !self.target.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !self
                .target
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|c| matches!(c,b'0'..=b'9'|b'a'..=b'f'))
            || !(1..=MAX_SIZE).contains(&self.size)
        {
            return Err(Error::Metadata);
        }
        Ok(format!(
            "spil-update/v1\n{}\n{}\n{}\n{}\n{}\n",
            self.version,
            self.target,
            self.kind.name(),
            self.sha256,
            self.size
        ))
    }

    pub fn verify(&self, key: &str, bytes: &[u8]) -> Result<(), Error> {
        self.verify_metadata(key)?;
        if self.size != bytes.len() as u64 || digest(bytes) != self.sha256 {
            return Err(Error::Artifact);
        }
        Ok(())
    }

    pub fn verify_metadata(&self, key: &str) -> Result<(), Error> {
        let public = UnparsedPublicKey::new(&ED25519, decode_key(key)?);
        let signature = BASE64_STANDARD
            .decode(&self.signature)
            .map_err(|_| Error::Signature)?;
        public
            .verify(self.message()?.as_bytes(), &signature)
            .map_err(|_| Error::Signature)
    }

    pub fn newer_than(&self, version: &str) -> Result<bool, Error> {
        let parse = |v: &str| Version::parse(v).map_err(|_| Error::Metadata);
        Ok(parse(&self.version)?
            .cmp_precedence(&parse(version)?)
            .is_gt())
    }
}
