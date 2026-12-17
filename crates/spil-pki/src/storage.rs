use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, PublicKeyData,
};
use rustls::RootCertStore;
use rustls::client::verify_server_cert_signed_by_trust_anchor;
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, UnixTime, pem::PemObject};
use rustls::server::ParsedCertificate;
use rustls::sign::CertifiedKey;
use tempfile::NamedTempFile;
use time::{Duration, OffsetDateTime};

use crate::{HubIdentity, PkiError, fingerprint, leaf_params};

pub(super) fn open(
    dir: &Path,
    hosts: &[String],
    external: Option<(&Path, &Path)>,
) -> Result<HubIdentity, PkiError> {
    let path = dir.join("identity.pem");
    if !path.try_exists()? {
        create(dir, &path, hosts)?;
    }
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() {
        return Err(PkiError::InsecureStorage);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(PkiError::InsecureStorage);
        }
    }
    let bytes = fs::read(&path)?;
    let [ca, leaf] = pair::<CertificateDer>(&bytes)?;
    let [ca_key, leaf_key] = pair::<PrivateKeyDer>(&bytes)?;
    let key = KeyPair::from_der_and_sign_algo(&ca_key, &PKCS_ECDSA_P256_SHA256)?;
    let spki = ParsedCertificate::try_from(&ca)?.subject_public_key_info();
    if spki.as_ref() != key.subject_public_key_info() {
        return Err(PkiError::InvalidIdentity);
    }
    let issuer = Issuer::from_ca_cert_der(&ca, key)?;
    let provider = aws_lc_rs::default_provider();
    let mut roots = RootCertStore::empty();
    roots.add(ca.clone())?;
    let (chain, key) = match external {
        Some((chain, key)) => (
            CertificateDer::pem_file_iter(chain)?.collect::<Result<Vec<_>, _>>()?,
            PrivateKeyDer::from_pem_file(key)?,
        ),
        None => {
            verify_server_cert_signed_by_trust_anchor(
                &ParsedCertificate::try_from(&leaf)?,
                &roots,
                &[],
                UnixTime::now(),
                provider.signature_verification_algorithms.all,
            )?;
            (vec![leaf], leaf_key)
        }
    };
    let server = CertifiedKey::from_der(chain, key, &provider)?;
    let pin = fingerprint(server.end_entity_cert()?);
    Ok(HubIdentity {
        ca,
        issuer,
        roots: roots.into(),
        server,
        pin,
    })
}

fn pair<T: PemObject>(bytes: &[u8]) -> Result<[T; 2], PkiError> {
    T::pem_slice_iter(bytes)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| PkiError::InvalidIdentity)
}

fn create(dir: &Path, path: &Path, hosts: &[String]) -> Result<(), PkiError> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir)?;

    let mut params = CertificateParams::default();
    params
        .distinguished_name
        .push(DnType::CommonName, "Spil Hub CA");
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::minutes(5);
    params.not_after = now + Duration::days(7300);
    let ca = CertifiedIssuer::self_signed(params, KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?)?;
    let mut names = hosts.to_vec();
    names.extend(["spil.local", "localhost", "127.0.0.1", "::1"].map(String::from));
    names.sort_unstable();
    names.dedup();
    let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
    let leaf = leaf_params("Spil Hub", names, ExtendedKeyUsagePurpose::ServerAuth)?
        .signed_by(&leaf_key, &ca)?;

    // Publish both pairs together. A concurrent first start must use the winner's keys.
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(ca.pem().as_bytes())?;
    file.write_all(ca.key().serialize_pem().as_bytes())?;
    file.write_all(leaf.pem().as_bytes())?;
    file.write_all(leaf_key.serialize_pem().as_bytes())?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(path) {
        Ok(_) => {
            #[cfg(unix)]
            fs::File::open(dir)?.sync_all()?;
        }
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.error.into()),
    }
    Ok(())
}
