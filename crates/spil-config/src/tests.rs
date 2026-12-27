use super::*;
use std::fs;

#[test]
fn profile_only_media_is_reviewed_and_compiled_before_switching() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    let mut ws = Workspace::open(&root, &tmp.path().join("private")).unwrap();
    ws.refresh().unwrap();
    let mut draft = ws.draft().unwrap();
    draft.config=serde_json::from_value(serde_json::json!({
        "buttons":{"light":{"id":"light"}},
        "pages":{"main":{"id":"main","placements":[{"button":"light","at":{"col":0,"row":0}}]}},
        "profiles":{"desk":{"id":"desk","home":"main","overrides":{"buttons":{"light":{"icon":"assets/key.svg"}}}}}
    })).unwrap();
    assert!(!ws.plan(&draft).unwrap().errors.is_empty());
    fs::write(root.join("assets/key.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5"/></svg>"#).unwrap();
    let plan = ws.plan(&draft).unwrap();
    assert_eq!(plan.assets.len(), 1);
    ws.apply(
        &ConfigApply {
            base: draft.base,
            config: draft.config,
            token: plan.token,
            message: "Desk icon".into(),
        },
        "test",
    )
    .unwrap();
    let icon = |config: &Config| {
        serde_json::to_value(config).unwrap()["profiles"]["desk"]["overrides"]["buttons"]["light"]["icon"].clone()
    };
    assert!(
        icon(&ws.resolved().unwrap())["asset"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(icon(ws.config()).to_string().contains("assets/key.svg"));
}

#[test]
fn invalid_first_import_cannot_be_replaced_by_a_browser_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    let mut ws = Workspace::open(&root, &tmp.path().join("private")).unwrap();
    fs::create_dir(root.join("buttons")).unwrap();
    let bad = root.join("buttons/incomplete.yaml");
    fs::write(&bad, "id: [").unwrap();
    assert!(ws.refresh().is_err());
    let draft = ConfigDraft {
        base: "initial".into(),
        config: Config::default(),
    };
    let plan = ws.plan(&draft).unwrap();
    let apply = ConfigApply {
        base: draft.base,
        config: draft.config,
        token: plan.token,
        message: "New deck".into(),
    };
    assert!(ws.apply(&apply, "browser").is_err());
    assert_eq!(fs::read_to_string(bad).unwrap(), "id: [");
}

#[test]
fn malformed_lock_and_missing_sound_cannot_poison_the_active_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    let mut ws = Workspace::open(&root, &tmp.path().join("private")).unwrap();
    ws.refresh().unwrap();
    let initial = ws.revision().to_owned();
    fs::write(root.join("assets.lock.yaml"), "entries: [").unwrap();
    assert!(ws.refresh().is_err());
    assert_eq!(ws.revision(), initial);
    fs::remove_file(root.join("assets.lock.yaml")).unwrap();
    let mut draft = ws.draft().unwrap();
    draft.config=serde_json::from_value(serde_json::json!({"buttons":{"lamp":{"id":"lamp","actions":[{"connector":"pc","action":"audio.play"}]}}})).unwrap();
    assert!(!ws.plan(&draft).unwrap().errors.is_empty());
}

fn edit(ws: &Workspace, label: &str) -> ConfigApply {
    let mut draft = ws.draft().unwrap();
    draft.config =
        serde_json::from_value(serde_json::json!({"buttons":{"lamp":{"id":"lamp","label":label}}}))
            .unwrap();
    let plan = ws.plan(&draft).unwrap();
    assert!(plan.errors.is_empty());
    ConfigApply {
        base: draft.base,
        config: draft.config,
        token: plan.token,
        message: format!("Label lamp {label}"),
    }
}

#[test]
fn applying_never_overwrites_an_unseen_disk_edit_or_a_new_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    let private = tmp.path().join("private");
    let mut ws = Workspace::open(&root, &private).unwrap();
    let first = edit(&ws, "Desk");
    let rev = ws.apply(&first, "cli").unwrap();
    let mut other = Workspace::open(&root, &private).unwrap();
    let stale = edit(&other, "stale");
    let next = edit(&ws, "Kitchen");
    let path = root.join("buttons/lamp.yaml");
    let old = fs::read(&path).unwrap();
    fs::write(&path, "id: lamp\nlabel: Edited\n").unwrap();
    assert!(matches!(ws.apply(&next, "cli"), Err(Error::Conflict)));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "id: lamp\nlabel: Edited\n"
    );
    assert!(ws.undo(&rev, "cli").is_err());
    fs::write(&path, old).unwrap();
    let updated = ws.apply(&next, "cli").unwrap();
    assert!(matches!(other.apply(&stale, "cli"), Err(Error::Conflict)));
    let undone = ws.undo(&updated, "cli").unwrap();
    assert_ne!(rev, undone);
    assert_eq!(ws.draft().unwrap().config, first.config);
}

#[test]
fn reviewed_path_bytes_are_bound_to_plan_and_undo_restores_the_original_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    let mut ws = Workspace::open(&root, &tmp.path().join("private")).unwrap();
    ws.refresh().unwrap();
    let path = root.join("assets/key.svg");
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5"/></svg>"#;
    fs::write(&path, svg).unwrap();
    let mut draft = ws.draft().unwrap();
    draft.config = serde_json::from_value(
        serde_json::json!({"buttons":{"lamp":{"id":"lamp","icon":"assets/key.svg"}}}),
    )
    .unwrap();
    let plan = ws.plan(&draft).unwrap();
    assert!(!plan.assets.is_empty());
    let apply = ConfigApply {
        base: draft.base,
        config: draft.config,
        token: plan.token,
        message: "Add lamp icon".into(),
    };
    fs::write(&path, format!("{svg}\n")).unwrap();
    assert!(matches!(ws.apply(&apply, "test"), Err(Error::Conflict)));
    assert!(!root.join("assets.lock.yaml").exists());
    fs::write(&path, svg).unwrap();
    let rev = ws.apply(&apply, "test").unwrap();
    assert!(root.join("assets.lock.yaml").exists());
    assert!(
        fs::read_to_string(root.join("buttons/lamp.yaml"))
            .unwrap()
            .contains("assets/key.svg")
    );
    ws.undo(&rev, "test").unwrap();
    assert!(!root.join("assets.lock.yaml").exists());
}
