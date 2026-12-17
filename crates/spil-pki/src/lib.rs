//! Hub identity, agent enrollment and pinned TLS.

mod storage;
mod tls;

use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;

use rcgen::{
    CertificateParams, CertificateSigningRequestParams, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, Issuer, KeyPair, KeyUsagePurpose, PKCS_ED25519, SerialNumber,
};
use rustls::RootCertStore;
use rustls::pki_types::{CertificateDer, pem};
use rustls::sign::CertifiedKey;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

pub use tls::client_config;

#[derive(Debug, thiserror::Error)]
pub enum PkiError {
    #[error("credential storage: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid PEM: {0}")]
    Pem(#[from] pem::Error),
    #[error("invalid hub identity bundle")]
    InvalidIdentity,
    #[error("expected a private, regular hub identity file")]
    InsecureStorage,
    #[error("invalid machine name")]
    InvalidMachine,
    #[error("expected a single DER Ed25519 certificate request")]
    InvalidRequest,
    #[error("expected a lowercase SHA-256 certificate pin")]
    InvalidPin,
    #[error("certificate error: {0}")]
    Certificate(#[from] rcgen::Error),
    #[error("certificate serial generation: {0}")]
    Random(#[from] getrandom::Error),
    #[error("TLS: {0}")]
    Tls(#[from] rustls::Error),
    #[error("client certificate verifier: {0}")]
    Verifier(#[from] rustls::server::VerifierBuilderError),
}

/// Long-lived agent issuer and the active TLS server identity.
#[derive(Debug)]
pub struct HubIdentity {
    ca: CertificateDer<'static>,
    issuer: Issuer<'static, KeyPair>,
    roots: Arc<RootCertStore>,
    server: CertifiedKey,
    pin: String,
}

impl HubIdentity {
    /// `hosts` adds DNS and IP SANs on first creation only, keeping existing pins stable.
    /// An external PEM chain (leaf first) and key override only the serving identity.
    pub fn open(
        dir: &Path,
        hosts: &[String],
        external: Option<(&Path, &Path)>,
    ) -> Result<Self, PkiError> {
        storage::open(dir, hosts, external)
    }

    pub fn fingerprint(&self) -> String {
        self.pin.clone()
    }

    pub fn ca_der(&self) -> Vec<u8> {
        self.ca.to_vec()
    }

    /// Sign a client-only leaf for a machine authorized by the pairing service.
    pub fn issue(&self, machine: &str, csr: &[u8]) -> Result<Vec<u8>, PkiError> {
        if machine.is_empty() || machine.len() > 128 || machine.chars().any(char::is_control) {
            return Err(PkiError::InvalidMachine);
        }
        if !single_request(csr) {
            return Err(PkiError::InvalidRequest);
        }
        // rcgen verifies proof of possession. Only the key crosses the trust boundary.
        let public_key = CertificateSigningRequestParams::from_der(&csr.into())?.public_key;
        if public_key.algorithm() != &PKCS_ED25519 {
            return Err(PkiError::InvalidRequest);
        }
        let params = leaf_params(machine, Vec::new(), ExtendedKeyUsagePurpose::ClientAuth)?;
        Ok(params.signed_by(&public_key, &self.issuer)?.der().to_vec())
    }
}

// rcgen accepts trailing bytes. Require exactly one bounded DER SEQUENCE.
fn single_request(der: &[u8]) -> bool {
    match der {
        [0x30, n @ 0..=127, body @ ..] => body.len() == usize::from(*n),
        [0x30, 0x81, n @ 128..=255, body @ ..] => body.len() == usize::from(*n),
        [0x30, 0x82, hi @ 1..=255, lo, body @ ..] => {
            der.len() <= 16_384 && body.len() == usize::from(u16::from_be_bytes([*hi, *lo]))
        }
        _ => false,
    }
}

/// Lowercase SHA-256 pin of a DER certificate.
pub fn fingerprint(der: &[u8]) -> String {
    let mut pin = String::with_capacity(64);
    for byte in Sha256::digest(der) {
        let _ = write!(pin, "{byte:02x}");
    }
    pin
}

#[derive(Debug)]
pub struct AgentKey(KeyPair);

impl AgentKey {
    pub fn generate() -> Result<Self, PkiError> {
        Ok(Self(KeyPair::generate_for(&PKCS_ED25519)?))
    }

    pub fn csr(&self) -> Result<Vec<u8>, PkiError> {
        let mut params = CertificateParams::default();
        params.distinguished_name = DistinguishedName::new();
        Ok(params.serialize_request(&self.0)?.der().to_vec())
    }

    /// Secret PKCS#8 key material for the agent's private store.
    pub fn to_der(&self) -> Vec<u8> {
        self.0.serialize_der()
    }
}

fn leaf_params(
    name: &str,
    hosts: Vec<String>,
    usage: ExtendedKeyUsagePurpose,
) -> Result<CertificateParams, PkiError> {
    let mut params = CertificateParams::new(hosts)?;
    params.distinguished_name.push(DnType::CommonName, name);
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![usage];
    params.use_authority_key_identifier_extension = true;
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::minutes(5);
    params.not_after = now + Duration::days(3650);
    // Re-enrolling the same key must produce a distinct, revocable leaf.
    let mut serial = [0; 16];
    getrandom::fill(&mut serial)?;
    params.serial_number = Some(SerialNumber::from_slice(&serial));
    Ok(params)
}
