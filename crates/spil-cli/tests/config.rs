#![allow(clippy::unwrap_used)]

mod common;

use std::fs;

use common::{ok, run};
use serde_json::Value;
use tempfile::tempdir;

#[test]
fn validate_checks_yaml_and_references_without_initializing_a_workspace() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("deck");
    fs::create_dir_all(root.join("buttons")).unwrap();
    let file = root.join("buttons/home.yaml");
    let args = [
        "validate",
        "--config-dir",
        "deck",
        "--security-dir",
        "private",
    ];
    let yaml = "id: home\nicon: https://offline.invalid/home.svg\n";
    fs::write(&file, yaml).unwrap();
    ok(&dir, &args);
    assert_eq!(fs::read_to_string(&file).unwrap(), yaml);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

    for (yaml, detail, location) in [
        ("id: home\navailable_when: [", "home.yaml", "column"),
        (
            "id: home\nicon: bad\n",
            "unrecognized asset reference",
            "line 2, column 7",
        ),
        (
            "id: home\nactive_when: {state: a.b, exists: 42}\n",
            "needs a boolean",
            "line 2, column 14",
        ),
        (
            "id: home\nactions: [{navigate: nowhere}]\n",
            "nowhere",
            "buttons/home",
        ),
    ] {
        fs::write(&file, yaml).unwrap();
        let output = run(&dir, &args);
        assert!(!output.status.success());
        let err = String::from_utf8_lossy(&output.stderr);
        assert_eq!(err.matches(detail).count(), 1, "{err}");
        assert!(err.contains("home.yaml") && err.contains(location), "{err}");
    }
}

#[test]
fn mutations_require_explicit_review_arguments() {
    let dir = tempdir().unwrap();
    for (args, required) in [
        (&["apply"][..], &["--base", "--token", "--message"][..]),
        (&["undo"], &["--base"]),
        (&apply("initial", "t", "  "), &["--message"]),
        (&apply("initial", "t", "..."), &["--message"]),
    ] {
        let output = run(&dir, args);
        assert!(!output.status.success());
        let err = String::from_utf8_lossy(&output.stderr);
        for flag in required {
            assert!(err.contains(flag), "{err}");
        }
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn plan_reports_blocking_asset_errors_without_committing() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("deck");
    fs::create_dir_all(root.join("buttons")).unwrap();
    fs::write(
        root.join("buttons/home.yaml"),
        "id: home\nicon: assets/missing.svg\n",
    )
    .unwrap();
    let args = |command| ["--config-dir", "deck", "--security-dir", "private", command];
    let output = run(&dir, &args("plan"));
    assert!(!output.status.success());
    assert!(!output.stdout.is_empty(), "{output:?}");
    let plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(!plan["errors"].as_array().unwrap().is_empty());
    assert_eq!(ok(&dir, &args("revision")).trim(), "initial");
    assert!(!dir.path().join("spil.d").exists());
    assert!(!dir.path().join("spil.private").exists());
}

fn apply<'a>(base: &'a str, token: &'a str, message: &'a str) -> [&'a str; 7] {
    [
        "apply",
        "--base",
        base,
        "--token",
        token,
        "--message",
        message,
    ]
}

#[test]
fn apply_binds_the_review_to_the_files_and_revision_and_undo_restores_the_parent() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("spil.d");
    fs::create_dir_all(root.join("buttons")).unwrap();
    let file = root.join("buttons/home.yaml");
    fs::write(&file, "id: home\nlabel: Home\nactions: [home]\n").unwrap();
    let revision = || ok(&dir, &["revision"]).trim().to_owned();
    let plan = || serde_json::from_str::<Value>(&ok(&dir, &["plan"])).unwrap();
    assert_eq!(revision(), "initial");
    let add = plan();
    assert_eq!(add["base"], "initial");
    assert!(!add["changes"].as_array().unwrap().is_empty());
    let token = add["token"].as_str().unwrap();
    assert!(!token.is_empty());
    let first = ok(&dir, &apply("initial", token, "Add home button"));
    let first = first.trim();
    assert_ne!(first, "initial");
    assert_eq!(revision(), first);
    let original = fs::read(&file).unwrap();

    let edit = "id: home\nlabel: Dashboard\nactions: [home]\n";
    fs::write(&file, edit).unwrap();
    let rename = plan();
    assert_eq!(rename["base"], first);
    let token = rename["token"].as_str().unwrap();
    assert!(
        !run(&dir, &apply("initial", token, "Stale edit"))
            .status
            .success()
    );
    fs::write(&file, "id: home\nlabel: Unreviewed\n").unwrap();
    let args = apply(first, token, "Rename home button");
    assert!(!run(&dir, &args).status.success());
    assert_eq!(revision(), first);

    fs::write(&file, edit).unwrap();
    let second = ok(&dir, &args);
    let second = second.trim();
    assert_ne!(second, first);
    assert!(!run(&dir, &["undo", "--base", first]).status.success());
    assert_eq!(revision(), second);
    let restored = ok(&dir, &["undo", "--base", second]);
    assert_ne!(restored.trim(), second);
    assert_eq!(revision(), restored.trim());
    assert_eq!(fs::read(&file).unwrap(), original);
}
