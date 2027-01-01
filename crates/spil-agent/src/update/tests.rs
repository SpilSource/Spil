#![allow(clippy::unwrap_used)]
use super::*;
use spil_update::{Kind, SignedRelease};

fn release() -> SignedRelease {
    SignedRelease {
        version: "1.2.0".into(),
        kind: Kind::Agent,
        target: target(),
        size: 123,
        sha256: "a".repeat(64),
        signature: String::new(),
    }
}

#[test]
fn decisions_are_scoped_to_this_binary_and_failed_versions_do_not_loop() {
    let mut r = release();
    assert_eq!(
        decision(&r, "1.1.0", UpdatePolicy::Manual, false, None),
        Decision::Skip
    );
    assert_eq!(
        decision(&r, "1.1.0", UpdatePolicy::Notify, false, None),
        Decision::Notify
    );
    assert_eq!(
        decision(&r, "1.1.0", UpdatePolicy::Auto, false, None),
        Decision::Install
    );
    for policy in [
        UpdatePolicy::Auto,
        UpdatePolicy::Notify,
        UpdatePolicy::Manual,
    ] {
        assert_eq!(decision(&r, "1.1.0", policy, true, None), Decision::Install);
        assert_eq!(
            decision(&r, "1.1.0", policy, true, Some(&r.sha256)),
            Decision::Skip
        );
        assert_eq!(decision(&r, "1.2.0", policy, true, None), Decision::Skip);
        assert_eq!(decision(&r, "2.0.0", policy, true, None), Decision::Skip);
    }
    r.kind = Kind::Hub;
    assert_eq!(
        decision(&r, "1.0.0", UpdatePolicy::Auto, true, None),
        Decision::Skip
    );
    r.kind = Kind::Agent;
    r.target.push_str("-other");
    assert_eq!(
        decision(&r, "1.0.0", UpdatePolicy::Auto, true, None),
        Decision::Skip
    );
}

#[test]
fn readiness_never_clobbers_a_file() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("health");
    ready(&file).unwrap();
    assert!(file.is_file());
    std::fs::write(&file, b"mine").unwrap();
    assert!(ready(&file).is_err());
    assert_eq!(std::fs::read(file).unwrap(), b"mine");
}
