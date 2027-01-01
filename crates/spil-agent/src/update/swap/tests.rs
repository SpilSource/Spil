#![allow(clippy::unwrap_used)]
use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn rollback_restores_original_and_relaunches_it_on_error_exit_or_timeout() {
    for candidate in [
        &b"not an executable"[..],
        b"#!/bin/sh\nexit 1",
        b"#!/bin/sh\nexec sleep 10",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop agent");
        let original = b"#!/bin/sh\nprintf '%s' \"$1\" > \"$2\"";
        fs::write(&path, original).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let output = dir.path().join("seen");
        let args = ["original args".into(), output.clone().into_os_string()];
        let (mut child, accepted) =
            replace(&path, candidate, &args, Duration::from_millis(250)).unwrap();
        assert!(!accepted);
        assert!(child.wait().unwrap().success());
        assert_eq!(fs::read(path).unwrap(), original);
        assert_eq!(fs::read(output).unwrap(), b"original args");
    }
}

#[test]
fn a_healthy_candidate_keeps_the_install_path_and_local_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent");
    fs::write(&path, b"old").unwrap();
    let new=b"#!/bin/sh\n[ \"$1\" = 'two words' ] || exit 1\n: > \"$SPIL_UPDATE_HEALTH\"\nexec sleep 10";
    let (mut child, accepted) =
        replace(&path, new, &["two words".into()], Duration::from_secs(3)).unwrap();
    assert!(accepted);
    assert_eq!(fs::read(&path).unwrap(), new);
    child.kill().unwrap();
    child.wait().unwrap();
}
