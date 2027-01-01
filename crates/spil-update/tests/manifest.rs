#![allow(clippy::unwrap_used)]

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::prelude::{BASE64_STANDARD, Engine};
use spil_update::{Error, Kind, SignedRelease};

// Independently construct the v1 signing input. The digest is SHA-256("abc").
fn fixture() -> (String, SignedRelease) {
    let pair = Ed25519KeyPair::generate().unwrap();
    let message = concat!(
        "spil-update/v1\n1.10.0+build.2\nlinux-x86_64\nagent\n",
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n3\n"
    );
    let release = SignedRelease {
        version: "1.10.0+build.2".into(),
        target: "linux-x86_64".into(),
        kind: Kind::Agent,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        size: 3,
        signature: BASE64_STANDARD.encode(pair.try_sign(message.as_bytes()).unwrap()),
    };
    (BASE64_STANDARD.encode(pair.public_key()), release)
}

#[test]
fn tampering_with_artifact_or_any_field_fails() {
    let (key, release) = fixture();
    assert_eq!(release.verify(&key, b"abd"), Err(Error::Artifact));
    assert_eq!(release.verify(&key, b"ab"), Err(Error::Artifact));
    assert_eq!(release.verify(&key, b"abc"), Ok(()));
    assert_eq!(release.verify_metadata(&fixture().0), Err(Error::Signature));
    for (field, value) in [
        ("version", serde_json::json!("1.10.0+build.3")),
        ("target", serde_json::json!("windows-aarch64")),
        ("kind", serde_json::json!("hub")),
        ("sha256", serde_json::json!("a".repeat(64))),
        ("size", serde_json::json!(4)),
        (
            "signature",
            serde_json::json!(BASE64_STANDARD.encode([0; 64])),
        ),
    ] {
        let mut json = serde_json::to_value(&release).unwrap();
        json[field] = value;
        let changed: SignedRelease = serde_json::from_value(json).unwrap();
        assert_eq!(
            changed.verify_metadata(&key),
            Err(Error::Signature),
            "{field}"
        );
    }
}

#[test]
fn semver_precedence_ignores_build_metadata_and_rejects_bad_versions() {
    let (_, mut release) = fixture();
    assert!(release.newer_than("1.9.9").unwrap());
    assert!(release.newer_than("1.10.0-rc.2").unwrap());
    assert!(!release.newer_than("1.10.0+build.1").unwrap());
    assert!(!release.newer_than("1.11.0").unwrap());
    assert!(release.newer_than("1.9").is_err());
    release.version = "v1.11.0".into();
    assert!(release.newer_than("1.10.0").is_err());
}

#[test]
fn malformed_metadata_is_rejected_even_with_a_matching_signature() {
    let (_, mut release) = fixture();
    let pair = Ed25519KeyPair::generate().unwrap();
    let key = BASE64_STANDARD.encode(pair.public_key());
    let hash = release.sha256.clone();
    for (version, target, digest, size) in [
        ("01.2.3", "linux-x86_64", hash.clone(), 3),
        ("1.2.3", "../outside", hash.clone(), 3),
        ("1.2.3", "linux-x86_64\nhub", hash.clone(), 3),
        ("1.2.3", "linux-x86_64", hash.to_uppercase(), 3),
        ("1.2.3", "linux-x86_64", "ab".into(), 3),
        ("1.2.3", "linux-x86_64", hash, 128 * 1024 * 1024 + 1),
    ] {
        let message = format!("spil-update/v1\n{version}\n{target}\nagent\n{digest}\n{size}\n");
        release.version = version.into();
        release.target = target.into();
        release.sha256 = digest;
        release.size = size;
        release.signature = BASE64_STANDARD.encode(pair.try_sign(message.as_bytes()).unwrap());
        assert!(release.verify_metadata(&key).is_err());
    }
}

#[test]
fn unknown_fields_and_malformed_credentials_fail_closed() {
    let (key, mut release) = fixture();
    let mut json = serde_json::to_value(&release).unwrap();
    json["url"] = serde_json::json!("untrusted");
    assert!(serde_json::from_value::<SignedRelease>(json).is_err());
    assert!(release.verify_metadata("wrong key").is_err());
    release.signature = "untrusted".into();
    assert!(release.verify_metadata(&key).is_err());
    assert!(!format!("{release:?}").contains("untrusted"));
}
