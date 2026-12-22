#![allow(clippy::unwrap_used)]

use std::fs;
use std::process::{Command, Output};

fn run(dir: &tempfile::TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_spil"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn ok(dir: &tempfile::TempDir, args: &[&str]) -> String {
    let output = run(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5"/></svg>"#;

#[test]
fn fresh_checkout_uses_real_vendored_url_bytes_without_network_and_rejects_tampering() {
    use spil_assets::Store;
    use spil_model::asset::{AssetLockEntry, MediaType};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("spil.d");
    let store = Store::open(&root).unwrap();
    let digest = store.put(SVG.as_bytes()).unwrap();
    let mut lock = store.load_lock().unwrap();
    lock.entries.insert(
        "url:https://offline.invalid/icon".parse().unwrap(),
        AssetLockEntry {
            sha256: digest,
            size: SVG.len() as u64,
            media_type: MediaType::Svg,
            etag: Some("\"1\"".into()),
            fetched_at: None,
        },
    );
    store.save_lock(&lock).unwrap();
    fs::create_dir(root.join("buttons")).unwrap();
    fs::write(
        root.join("buttons/key.yaml"),
        format!("id: key\nicon: {{url: https://offline.invalid/icon, sha256: {digest}}}\n"),
    )
    .unwrap();
    let output = ok(&dir, &["assets", "resolve"]);
    assert!(
        output.contains("unchanged") && output.contains(&digest.to_string()),
        "{output}"
    );
    assert!(!ok(&dir, &["audit"]).contains("fetching"));
    let hex = digest.hex();
    fs::write(
        root.join("assets/.store/sha256").join(&hex[..2]).join(&hex),
        "tampered",
    )
    .unwrap();
    assert!(!run(&dir, &["assets", "resolve"]).status.success());
    assert!(!run(&dir, &["assets", "scrub"]).status.success());
    assert_eq!(store.load_lock().unwrap(), lock);
}

#[test]
fn gc_retains_soundboard_and_other_config_and_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("spil.d");
    let mut hashes = Vec::new();
    for i in 0..5 {
        let name = format!("asset{i}.svg");
        fs::write(dir.path().join(&name), format!("{SVG}{}", " ".repeat(i))).unwrap();
        let output = ok(&dir, &["assets", "add", &name]);
        hashes.push(
            output
                .split_whitespace()
                .find(|s| s.starts_with("sha256:"))
                .unwrap()
                .to_owned(),
        );
    }
    fs::remove_file(root.join("assets.lock.yaml")).unwrap();
    fs::write(
        root.join("soundboard.json"),
        serde_json::json!({"pads":[
            {"sound":hashes[0],"icon":hashes[1]}, {"sound":hashes[0],"icon":null}
        ]})
        .to_string(),
    )
    .unwrap();
    fs::create_dir(root.join("other")).unwrap();
    fs::write(
        root.join("other/template.yml"),
        format!("icon: {{asset: {}}}\n", hashes[2]),
    )
    .unwrap();
    fs::write(
        root.join("other/config.json"),
        format!(r#"{{"icon":"\u0073{}"}}"#, &hashes[3][1..]),
    )
    .unwrap();
    let plan = ok(&dir, &["assets", "gc"]);
    assert!(plan.contains(&hashes[4]));
    assert!(hashes[..4].iter().all(|h| !plan.contains(h)));
    let invalid = root.join("broken.yaml");
    fs::write(&invalid, "bad: [").unwrap();
    assert!(!run(&dir, &["assets", "gc", "--delete"]).status.success());
    fs::remove_file(invalid).unwrap();
    assert_eq!(ok(&dir, &["assets", "gc"]), plan);
    ok(&dir, &["assets", "gc", "--delete"]);
    for (i, hash) in hashes.iter().enumerate() {
        let hex = hash.strip_prefix("sha256:").unwrap();
        assert_eq!(
            root.join("assets/.store/sha256")
                .join(&hex[..2])
                .join(hex)
                .exists(),
            i != 4
        );
    }
}

#[test]
fn import_is_exclusive_and_changes_are_planned_before_locking() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("spil.d");
    let source = dir.path().join("key.svg");
    fs::write(&source, SVG).unwrap();
    let add = ["assets", "add", "key.svg"];
    assert!(ok(&dir, &add).contains("assets/key.svg"));
    fs::write(source, "invalid").unwrap();
    assert!(!run(&dir, &add).status.success());
    assert_eq!(
        fs::read_to_string(root.join("assets/key.svg")).unwrap(),
        SVG
    );
    fs::create_dir(root.join("buttons")).unwrap();
    fs::write(
        root.join("buttons/key.yaml"),
        "id: key\nicon: assets/key.svg\n",
    )
    .unwrap();
    let lock = root.join("assets.lock.yaml");
    let before = fs::read(&lock).unwrap();
    fs::write(root.join("assets/key.svg"), format!("{SVG}\n")).unwrap();
    assert!(ok(&dir, &["assets", "resolve", "--plan"]).contains("changed"));
    assert_eq!(fs::read(&lock).unwrap(), before);
    assert!(ok(&dir, &["assets", "resolve"]).contains("sha256:"));
    assert_ne!(fs::read(&lock).unwrap(), before);
    assert!(ok(&dir, &["audit"]).contains("path:assets/key.svg"));
    let candidates = ok(&dir, &["assets", "gc"]);
    assert!(candidates.contains("sha256:"));
    assert_eq!(ok(&dir, &["assets", "gc"]), candidates);
    assert!(ok(&dir, &["assets", "scrub"]).contains("0 corrupt"));
}

#[test]
fn approval_is_local_and_denials_are_audited() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("spil.d");
    fs::create_dir_all(root.join("buttons")).unwrap();
    fs::write(
        root.join("buttons/key.yaml"),
        "id: key\nicon: https://CDN.example/key.svg\n",
    )
    .unwrap();
    fs::write(
        root.join("assets-fetch.json"),
        r#"{"approved_hosts":["cdn.example"]}"#,
    )
    .unwrap();
    let plan = ok(&dir, &["assets", "resolve", "--plan"]);
    assert!(
        plan.contains("needs resolve") && plan.contains("cdn.example"),
        "{plan}"
    );
    assert!(!run(&dir, &["assets", "resolve"]).status.success());
    assert!(ok(&dir, &["audit"]).contains("--network"));
    assert!(
        !run(&dir, &["assets", "resolve", "--network"])
            .status
            .success()
    );
    let audit = ok(&dir, &["audit"]);
    assert!(
        audit.contains("cdn.example") && audit.contains("approv"),
        "{audit}"
    );
    assert!(!root.join("assets.lock.yaml").exists());
    let bad = run(
        &dir,
        &["assets", "--security-dir", "spil.d", "resolve", "--network"],
    );
    assert!(!bad.status.success() && String::from_utf8_lossy(&bad.stderr).contains("outside"));
}
