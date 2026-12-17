use std::fs;

use rcgen::{
    BasicConstraints, CertificateParams, CertificateSigningRequestParams, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, PKCS_ED25519, PublicKeyData,
};
use rustls::RootCertStore;
use rustls::client::{verify_server_cert_signed_by_trust_anchor, verify_server_name};
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::ParsedCertificate;
use spil_pki::{AgentKey, HubIdentity, fingerprint};
use tempfile::tempdir;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn pin_is_lowercase_sha256() {
    assert_eq!(
        fingerprint(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn persistent_unique_identity_and_corruption_fails_closed() -> TestResult {
    let base = tempdir()?;
    let dir = base.path().join("pki");
    let hub = HubIdentity::open(&dir, &[], None)?;
    let other = HubIdentity::open(&base.path().join("other"), &[], None)?;
    assert_ne!(other.ca_der(), hub.ca_der());
    assert_ne!(other.fingerprint(), hub.fingerprint());
    let reopened = HubIdentity::open(&dir, &["new.local".into()], None)?;
    assert_eq!(hub.ca_der(), reopened.ca_der());
    assert_eq!(hub.fingerprint(), reopened.fingerprint());
    let file = dir.join("identity.pem");
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&dir)?.permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o600);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
        assert!(HubIdentity::open(&dir, &[], None).is_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
    }
    fs::write(&file, "broken")?;
    assert!(HubIdentity::open(&dir, &[], None).is_err());
    assert_eq!(fs::read_to_string(file)?, "broken");
    Ok(())
}

#[test]
fn mismatched_ca_and_server_pairs_fail_closed() -> TestResult {
    let first = tempdir()?;
    let second = tempdir()?;
    HubIdentity::open(first.path(), &[], None)?;
    HubIdentity::open(second.path(), &[], None)?;
    let file = first.path().join("identity.pem");
    let original = fs::read_to_string(&file)?;
    let other = fs::read_to_string(second.path().join("identity.pem"))?;
    let header = "-----BEGIN CERTIFICATE-----";
    let ca = &original[..original.rfind(header).ok_or("missing certificate")?];
    let server = &other[other.rfind(header).ok_or("missing certificate")?..];
    fs::write(file, format!("{ca}{server}"))?;
    assert!(HubIdentity::open(first.path(), &[], None).is_err());
    Ok(())
}

#[test]
fn agent_key_is_ed25519_and_csr_proves_possession() -> TestResult {
    let key = AgentKey::generate()?;
    assert!(!key.to_der().is_empty());
    let recovered = KeyPair::try_from(key.to_der())?;
    assert_eq!(recovered.algorithm(), &PKCS_ED25519);
    let csr = key.csr()?;
    let parsed = CertificateSigningRequestParams::from_der(&csr.into())?;
    assert_eq!(parsed.public_key.algorithm(), &PKCS_ED25519);
    assert_eq!(parsed.public_key.der_bytes(), recovered.public_key_raw());
    Ok(())
}

#[test]
fn rejects_malformed_tampered_and_non_ed25519_requests() -> TestResult {
    let dir = tempdir()?;
    let hub = HubIdentity::open(dir.path(), &[], None)?;
    assert!(hub.issue("desk", b"malformed").is_err());
    let mut csr = AgentKey::generate()?.csr()?;
    assert!(!csr.is_empty());
    let last = csr.len() - 1;
    csr[last] ^= 1;
    assert!(hub.issue("desk", &csr).is_err());
    csr[last] ^= 1;
    let first = hub.issue("desk", &csr)?;
    let second = hub.issue("desk", &csr)?;
    assert_ne!(first, second);
    assert!(hub.issue("", &csr).is_err());
    assert!(hub.issue("desk\n", &csr).is_err());
    csr.push(0);
    assert!(hub.issue("desk", &csr).is_err());
    let p256 = CertificateParams::default().serialize_request(&KeyPair::generate()?)?;
    assert!(hub.issue("desk", p256.der()).is_err());
    Ok(())
}

#[test]
fn csr_cannot_select_subject_names_or_signing_and_server_usages() -> TestResult {
    let dir = tempdir()?;
    let hub = HubIdentity::open(dir.path(), &[], None)?;
    let key = KeyPair::generate_for(&PKCS_ED25519)?;
    let mut params = CertificateParams::new(vec!["attacker.test".into()])?;
    params
        .distinguished_name
        .push(DnType::CommonName, "impostor");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let csr = params.serialize_request(&key)?;
    let der = CertificateDer::from(hub.issue("desk", csr.der())?);
    assert!(der.windows(4).any(|s| s == b"desk"));
    assert!(!der.windows(8).any(|s| s == b"impostor"));
    let issuer = Issuer::from_ca_cert_der(&der, key)?;
    assert_eq!(issuer.key_usages(), &[KeyUsagePurpose::DigitalSignature]);
    let cert = ParsedCertificate::try_from(&der)?;
    assert!(verify_server_name(&cert, &"attacker.test".try_into()?).is_err());
    let mut roots = RootCertStore::empty();
    roots.add(hub.ca_der().into())?;
    let algs = aws_lc_rs::default_provider().signature_verification_algorithms;
    assert!(
        verify_server_cert_signed_by_trust_anchor(&cert, &roots, &[], UnixTime::now(), algs.all)
            .is_err()
    );
    Ok(())
}
