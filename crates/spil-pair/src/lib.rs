//! Single-use SPAKE2 enrollment over an established TLS connection.
//!
//! Both peers supply their local TLS exporter and the hub leaf's SHA-256
//! fingerprint (64 hex digits). Only [`Offer`], [`Challenge`], [`Proof`] and
//! [`Grant`] cross the wire, in that order. The transport must bound frames
//! before JSON decoding. The hub must rate-limit starts and atomically consume
//! the pairing window before issuing a certificate.
//!
//! DER is authenticated as opaque bytes (1–8,000 bytes per CSR or certificate).
//! The issuer validates the CSR and controls certificate policy; the agent
//! checks the certificate against its key.

use std::fmt;

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Group, Identity, Password, Spake2};

type Exchange = Spake2<Ed25519Group>;
type Tag = [u8; 32];

const CHALLENGE: &[u8] = b"spil-pair/v1/hub-challenge";
const PROOF: &[u8] = b"spil-pair/v1/agent-proof";
const GRANT: &[u8] = b"spil-pair/v1/hub-grant";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("expected six ASCII digits")]
    InvalidPin,
    #[error("invalid machine identifier")]
    InvalidMachine,
    #[error("expected a SHA-256 certificate fingerprint in hex")]
    InvalidFingerprint,
    #[error("expected 1–8,000 bytes of DER")]
    InvalidPayload,
    #[error("pairing authentication failed")]
    Authentication,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    share: Vec<u8>,
    csr: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Challenge {
    share: Vec<u8>,
    tag: Tag,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    tag: Tag,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    cert: Vec<u8>,
    tag: Tag,
}

pub struct Client(Exchange);
pub struct Confirmation(Session);
pub struct Server {
    session: Session,
    csr: Vec<u8>,
}
pub struct Verified(Server);

macro_rules! opaque_debug {
    ($($name:ident),+) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )+};
}

opaque_debug!(
    Client,
    Server,
    Verified,
    Confirmation,
    Offer,
    Challenge,
    Proof,
    Grant
);

fn check_der_size(der: &[u8]) -> Result<(), Error> {
    // At most four JSON bytes per octet, plus share/tag and field names,
    // within the hub's 32 KiB pairing frame limit.
    if !(1..=8_000).contains(&der.len()) {
        return Err(Error::InvalidPayload);
    }
    Ok(())
}

fn inputs(
    pin: &str,
    machine: &str,
    fingerprint: &str,
    exporter: &[u8; 32],
    csr: &[u8],
) -> Result<(Password, Identity, Identity), Error> {
    if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::InvalidPin);
    }
    if !(1..=64).contains(&machine.len())
        || !machine
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
    {
        return Err(Error::InvalidMachine);
    }
    if fingerprint.len() != 64 || !fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::InvalidFingerprint);
    }
    check_der_size(csr)?;

    // SPAKE2 binds both identities and both fresh shares into the shared
    // key. Only the last field of each identity can vary in length.
    let agent = Sha256::new()
        .chain_update(b"spil-pair/v1/agent")
        .chain_update(Sha256::digest(csr))
        .chain_update(machine)
        .finalize();
    let hub = Sha256::new()
        .chain_update(b"spil-pair/v1/hub")
        .chain_update(exporter)
        .chain_update(fingerprint.to_ascii_lowercase())
        .finalize();
    Ok((
        Password::new(pin.as_bytes()),
        Identity::new(&agent),
        Identity::new(&hub),
    ))
}

struct Session(Hmac<Sha256>);

impl Session {
    fn derive(exchange: Exchange, share: &[u8]) -> Result<Self, Error> {
        // spake2 0.4 checks the role byte and decompresses the point, but
        // does not require a canonical, nonidentity prime-order element.
        let encoded = share.get(1..).ok_or(Error::Authentication)?;
        let point = Ed25519Group::bytes_to_element(encoded).ok_or(Error::Authentication)?;
        if point.is_small_order()
            || !point.is_torsion_free()
            || point.compress().as_bytes() != encoded
        {
            return Err(Error::Authentication);
        }
        let key = exchange.finish(share).map_err(|_| Error::Authentication)?;
        Hmac::new_from_slice(&key)
            .map(Self)
            .map_err(|_| Error::Authentication)
    }

    fn mac(&self, domain: &[u8], data: &[u8]) -> Hmac<Sha256> {
        self.0.clone().chain_update(domain).chain_update(data)
    }

    fn sign(&self, domain: &[u8], data: &[u8]) -> Tag {
        self.mac(domain, data).finalize().into_bytes().into()
    }

    fn verify(&self, domain: &[u8], data: &[u8], tag: &Tag) -> Result<(), Error> {
        self.mac(domain, data)
            .verify_slice(tag)
            .map_err(|_| Error::Authentication)
    }
}

impl Client {
    pub fn start(
        pin: &str,
        machine: &str,
        fingerprint: &str,
        exporter: &[u8; 32],
        csr: Vec<u8>,
    ) -> Result<(Self, Offer), Error> {
        let (password, agent, hub) = inputs(pin, machine, fingerprint, exporter, &csr)?;
        let (exchange, share) = Exchange::start_a(&password, &agent, &hub);
        Ok((Self(exchange), Offer { share, csr }))
    }

    pub fn respond(self, challenge: Challenge) -> Result<(Confirmation, Proof), Error> {
        let session = Session::derive(self.0, &challenge.share)?;
        session.verify(CHALLENGE, &[], &challenge.tag)?;
        let tag = session.sign(PROOF, &[]);
        Ok((Confirmation(session), Proof { tag }))
    }
}

impl Server {
    pub fn start(
        pin: &str,
        machine: &str,
        fingerprint: &str,
        exporter: &[u8; 32],
        offer: Offer,
    ) -> Result<(Self, Challenge), Error> {
        let (password, agent, hub) = inputs(pin, machine, fingerprint, exporter, &offer.csr)?;
        let (exchange, share) = Exchange::start_b(&password, &agent, &hub);
        let session = Session::derive(exchange, &offer.share)?;
        let tag = session.sign(CHALLENGE, &[]);
        Ok((
            Self {
                session,
                csr: offer.csr,
            },
            Challenge { share, tag },
        ))
    }

    pub fn verify(self, proof: Proof) -> Result<Verified, Error> {
        self.session.verify(PROOF, &[], &proof.tag)?;
        Ok(Verified(self))
    }
}

impl Verified {
    pub fn csr(&self) -> &[u8] {
        &self.0.csr
    }

    pub fn issue(self, cert: Vec<u8>) -> Result<Grant, Error> {
        check_der_size(&cert)?;
        let tag = self.0.session.sign(GRANT, &cert);
        Ok(Grant { cert, tag })
    }
}

impl Confirmation {
    pub fn finish(self, grant: Grant) -> Result<Vec<u8>, Error> {
        check_der_size(&grant.cert)?;
        self.0.verify(GRANT, &grant.cert, &grant.tag)?;
        Ok(grant.cert)
    }
}
