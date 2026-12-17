use std::{fs, io, sync::Arc};

use rcgen::{CertificateParams, CertifiedIssuer, KeyPair};
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::{
    ClientConfig, HandshakeKind, NamedGroup, ProtocolVersion, RootCertStore, ServerConfig,
};
use spil_pki::{AgentKey, HubIdentity, client_config, fingerprint};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::{TlsAcceptor, TlsConnector};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Chain = Vec<CertificateDer<'static>>;

async fn connect(
    server: ServerConfig,
    client: ClientConfig,
    host: &str,
) -> io::Result<(Chain, Chain)> {
    let acceptor = TlsAcceptor::from(Arc::new(server));
    let connector = TlsConnector::from(Arc::new(client));
    let name = host.to_owned().try_into().map_err(io::Error::other)?;
    let (a, b) = tokio::io::duplex(16_384);
    let (mut hub, mut agent) = tokio::try_join!(acceptor.accept(a), connector.connect(name, b))?;
    let connection = hub.get_ref().1;
    assert_eq!(
        connection.protocol_version(),
        Some(ProtocolVersion::TLSv1_3)
    );
    assert_eq!(connection.handshake_kind(), Some(HandshakeKind::Full));
    assert_eq!(
        connection.negotiated_key_exchange_group().map(|g| g.name()),
        Some(NamedGroup::X25519MLKEM768)
    );
    agent.write_all(b"ping").await?;
    agent.flush().await?;
    let mut buf = [0; 4];
    hub.read_exact(&mut buf).await?;
    assert_eq!(&buf, b"ping");
    Ok((
        hub.get_ref()
            .1
            .peer_certificates()
            .unwrap_or_default()
            .to_vec(),
        agent
            .get_ref()
            .1
            .peer_certificates()
            .unwrap_or_default()
            .to_vec(),
    ))
}

#[tokio::test]
async fn browser_trusts_local_ca_for_dns_and_ip_sans_but_not_tls12() -> TestResult {
    let dir = tempdir()?;
    let hosts = ["studio.example".to_owned(), "192.0.2.1".to_owned()];
    let hub = HubIdentity::open(dir.path(), &hosts, None)?;
    let mut roots = RootCertStore::empty();
    roots.add(hub.ca_der().into())?;
    let browser = |version| {
        ClientConfig::builder_with_provider(aws_lc_rs::default_provider().into())
            .with_protocol_versions(&[version])
            .map(|builder| {
                builder
                    .with_root_certificates(roots.clone())
                    .with_no_client_auth()
            })
    };
    for host in [
        "localhost",
        "spil.local",
        "127.0.0.1",
        "::1",
        &hosts[0],
        &hosts[1],
    ] {
        let client = browser(&rustls::version::TLS13)?;
        let (peer, chain) = connect(hub.server_config()?, client, host).await?;
        assert!(peer.is_empty());
        assert_eq!(fingerprint(&chain[0]), hub.fingerprint());
    }
    let legacy = browser(&rustls::version::TLS12)?;
    assert!(
        connect(hub.server_config()?, legacy, "localhost")
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn pairing_then_mutual_tls_across_restart_and_foreign_agent_rejected() -> TestResult {
    let dir = tempdir()?;
    let hub = HubIdentity::open(dir.path(), &[], None)?;
    let server = hub.server_config()?;
    assert_eq!(server.send_tls13_tickets, 0);
    assert!(!server.session_storage.can_cache());
    let pin = hub.fingerprint();
    let client = client_config(&pin, None)?;
    let (peer, _) = connect(server, client, "discovered.local").await?;
    assert!(peer.is_empty());
    let key = AgentKey::generate()?;
    let csr = key.csr()?;
    let cert = hub.issue("desk", &csr)?;
    let hub = HubIdentity::open(dir.path(), &[], None)?;
    let client = client_config(&pin, Some((&cert, &key.to_der())))?;
    let (peer, _) = connect(hub.server_config()?, client, "discovered.local").await?;
    assert_eq!(peer, [CertificateDer::from(cert)]);

    let other = HubIdentity::open(&dir.path().join("other"), &[], None)?;
    let foreign = other.issue("desk", &csr)?;
    let client = client_config(&pin, Some((&foreign, &key.to_der())))?;
    assert!(
        connect(hub.server_config()?, client, "localhost")
            .await
            .is_err()
    );
    Ok(())
}

#[test]
fn generated_chain_supports_browser_signature_schemes() -> TestResult {
    use rustls::pki_types::{PrivateKeyDer, pem::PemObject};
    let dir = tempdir()?;
    HubIdentity::open(dir.path(), &[], None)?;
    // Chromium does not advertise Ed25519 for TLS CertificateVerify.
    for key in PrivateKeyDer::pem_file_iter(dir.path().join("identity.pem"))? {
        let signer = aws_lc_rs::sign::any_supported_type(&key?)?;
        assert!(
            signer
                .choose_scheme(&[
                    rustls::SignatureScheme::ECDSA_NISTP256_SHA256,
                    rustls::SignatureScheme::RSA_PSS_SHA256
                ])
                .is_some()
        );
    }
    Ok(())
}

#[tokio::test]
async fn pin_is_mandatory_even_with_agent_credentials() -> TestResult {
    let dir = tempdir()?;
    let hub = HubIdentity::open(dir.path(), &[], None)?;
    let key = AgentKey::generate()?;
    let cert = hub.issue("desk", &key.csr()?)?;
    for identity in [None, Some((cert.as_slice(), key.to_der().as_slice()))] {
        for pin in ["", "aa", &"x".repeat(64), &"a".repeat(65)] {
            assert!(client_config(pin, identity).is_err());
        }
        let client = client_config(&fingerprint(&hub.ca_der()), identity)?;
        assert!(
            connect(hub.server_config()?, client, "localhost")
                .await
                .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_copied_leaf_without_its_signing_key_does_not_authenticate() -> TestResult {
    let dir = tempdir()?;
    let hub = HubIdentity::open(dir.path(), &[], None)?;
    let client = client_config(&hub.fingerprint(), None)?;
    let (_, chain) = connect(hub.server_config()?, client.clone(), "localhost").await?;
    let wrong_key = PrivatePkcs8KeyDer::from(AgentKey::generate()?.to_der());
    let signer = aws_lc_rs::default_provider()
        .key_provider
        .load_private_key(wrong_key.into())?;
    let mut fake = hub.server_config()?;
    fake.cert_resolver = Arc::new(SingleCertAndKey::from(CertifiedKey::new(chain, signer)));
    assert!(connect(fake, client, "localhost").await.is_err());
    Ok(())
}

#[tokio::test]
async fn external_pem_serves_full_chain_and_keeps_private_ca_for_agents() -> TestResult {
    let dir = tempdir()?;
    let local = HubIdentity::open(dir.path(), &[], None)?;
    let key = KeyPair::generate()?;
    let issuer = CertifiedIssuer::self_signed(CertificateParams::default(), KeyPair::generate()?)?;
    let leaf = CertificateParams::new(vec!["deck.example".into()])?.signed_by(&key, &issuer)?;
    let chain = dir.path().join("chain.pem");
    let private = dir.path().join("server.pem");
    fs::write(&chain, leaf.pem() + &issuer.pem())?;
    fs::write(&private, key.serialize_pem())?;
    let hub = HubIdentity::open(dir.path(), &[], Some((&chain, &private)))?;
    assert_eq!(hub.ca_der(), local.ca_der());
    assert_eq!(hub.fingerprint(), fingerprint(leaf.der()));
    let agent = AgentKey::generate()?;
    let cert = local.issue("desk", &agent.csr()?)?;
    let client = client_config(&hub.fingerprint(), Some((&cert, &agent.to_der())))?;
    let (peer, served) = connect(hub.server_config()?, client, "deck.example").await?;
    assert_eq!(peer, [CertificateDer::from(cert)]);
    assert_eq!(served, [leaf.der().clone(), issuer.der().clone()]);
    fs::write(&private, KeyPair::generate()?.serialize_pem())?;
    assert!(HubIdentity::open(dir.path(), &[], Some((&chain, &private))).is_err());
    let reopened = HubIdentity::open(dir.path(), &[], None)?;
    assert_eq!(reopened.fingerprint(), local.fingerprint());
    Ok(())
}
