#![allow(clippy::unwrap_used)]

use std::{fs, process::Command};

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::prelude::{BASE64_STANDARD, Engine};
use spil_update::SignedRelease;

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_spil-sign"));
    cmd.env_remove("SPIL_UPDATE_SIGNING_KEY")
        .env_remove("SPIL_UPDATE_PUBLIC_KEY");
    cmd
}

#[cfg(unix)]
#[test]
fn keygen_is_private_exclusive_and_prints_only_raw_public_key() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let generate = || cli().arg("keygen").arg(&path).output().unwrap();
    let out = generate();
    assert!(out.status.success());
    assert!(path.exists());
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let original = fs::read_to_string(&path).unwrap();
    let der = BASE64_STANDARD.decode(original.trim()).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(&der).unwrap();
    let public = BASE64_STANDARD.encode(pair.public_key());
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), public);
    assert!(out.stderr.is_empty());
    assert!(!generate().status.success());
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn sign_verify_and_reject_modified_artifact() {
    let pair = Ed25519KeyPair::generate().unwrap();
    let private = BASE64_STANDARD.encode(pair.to_pkcs8v1().unwrap());
    let public = BASE64_STANDARD.encode(pair.public_key());
    let dir = tempfile::tempdir().unwrap();
    let artifact = dir.path().join("artifact");
    let manifest = dir.path().join("manifest.json");
    let verify = || {
        cli()
            .env("SPIL_UPDATE_PUBLIC_KEY", &public)
            .arg("verify")
            .arg(&manifest)
            .arg(&artifact)
            .output()
            .unwrap()
    };
    let sign = |key: &str, kind: &str| {
        cli()
            .env("SPIL_UPDATE_SIGNING_KEY", key)
            .args([
                "sign",
                "--version",
                "1.2.3",
                "--target",
                "windows-aarch64",
                "--kind",
                kind,
            ])
            .arg(&artifact)
            .output()
            .unwrap()
    };
    fs::write(&artifact, b"abc").unwrap();
    for kind in ["agent", "hub", "image", "package"] {
        let out = sign(&private, kind);
        assert!(out.status.success());
        assert!(out.stderr.is_empty());
        assert!(!out.stdout.is_empty());
        let release: SignedRelease = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(serde_json::to_value(&release).unwrap()["kind"], kind);
        assert!(release.verify(&public, b"abc").is_ok());
        fs::write(&manifest, out.stdout).unwrap();
        assert!(verify().status.success());
    }
    fs::write(&artifact, b"bad").unwrap();
    assert!(!verify().status.success());
    let out = sign("DO_NOT_LOG", "agent");
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&out.stderr).contains("DO_NOT_LOG"));
    fs::File::create(&artifact)
        .unwrap()
        .set_len(128 * 1024 * 1024 + 1)
        .unwrap();
    assert!(!sign(&private, "agent").status.success());
}
