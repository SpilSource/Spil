use super::*;
use serde_json::json;
use std::collections::BTreeMap;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn request() -> TemplateRequest {
    TemplateRequest {
        base: "initial".into(),
        source: "github:user/repo@v1".into(),
        commit: SHA.into(),
        name: "lights".into(),
        mode: TemplateMode::Linked,
        inputs: BTreeMap::new(),
    }
}

fn bundle() -> Source {
    Source{commit:SHA.into(),files:BTreeMap::from([
        ("template.yaml".into(),b"name: lights\nversion: 1.0.0\ninputs: {}\n".to_vec()),
        ("buttons/lamp.yaml".into(),b"id: lamp\nlabel: Lamp\nactions:\n  - connector: mock\n    action: toggle\n    params: {key: lamp}\n".to_vec()),
        ("pages/home.yaml".into(),b"id: home\nplacements: [{button: lamp, at: {col: 0, row: 0}}]\n".to_vec()),
        ("profiles/desk.yaml".into(),b"id: desk\nhome: home\n".to_vec()),
    ])}
}

#[test]
fn review_is_bound_to_commit_and_requires_exact_effect_approval() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    let private = temp.path().join("keys");
    let mut ws = Workspace::open(&root, &private).unwrap();
    let mut changed = bundle();
    changed.commit = "a".repeat(40);
    assert!(prepare(&ws, &request(), Some(changed)).is_err());
    let (review, config) = prepare(&ws, &request(), Some(bundle())).unwrap();
    assert!(review.plan.errors.is_empty(), "{:?}", review.plan.errors);
    assert_eq!(review.effects.len(), 1);
    assert!(review.effects[0].changed);
    let mut approval = TemplateApproval {
        request: request(),
        token: review.plan.token.clone(),
        approved: vec![],
    };
    assert!(install(&mut ws, &approval, "tests", review, config).is_err());
    assert!(!root.join("spil.lock").exists());
    approval.approved.push(0);
    let (review, config) = prepare(&ws, &request(), Some(bundle())).unwrap();
    let base = install(&mut ws, &approval, "tests", review, config).unwrap();
    let mut ws = Workspace::open(&root, &private).unwrap();
    assert_eq!(ws.config().template_locks["lights"].commit, SHA);
    let update = TemplateRequest {
        base: base.clone(),
        source: "github:other/repo@v1".into(),
        ..request()
    };
    assert!(matches!(
        prepare(&ws, &update, Some(bundle())),
        Err(Error::Identity)
    ));
    let update = TemplateRequest {
        source: "github:user/repo@v2".into(),
        ..update
    };
    let (review, _) = prepare(&ws, &update, Some(bundle())).unwrap();
    assert!(!review.effects[0].changed);
    assert_eq!(
        json!(ws.config())["buttons"]["tpl.lights.lamp"]["label"],
        "Lamp"
    );
    assert!(root.join("spil.lock").exists());
    let detach = TemplateRequest {
        base,
        mode: TemplateMode::Eject,
        ..request()
    };
    let review = plan(&ws, &detach).unwrap();
    let approval = TemplateApproval {
        request: detach,
        token: review.plan.token,
        approved: vec![],
    };
    let detached = apply(&mut ws, &approval, "tests").unwrap();
    assert!(ws.config().templates.is_empty());
    assert_eq!(ws.config().buttons.len(), 1);
    assert!(!root.join("spil.lock").exists());
    ws.undo(&detached, "tests").unwrap();
    assert_eq!(ws.config().template_locks["lights"].commit, SHA);
}

#[test]
fn changing_request_or_effects_invalidates_the_plan() {
    let temp = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(&temp.path().join("repo"), &temp.path().join("keys")).unwrap();
    let (review, _) = prepare(&ws, &request(), Some(bundle())).unwrap();
    let approval = TemplateApproval {
        request: request(),
        token: review.plan.token,
        approved: vec![0],
    };
    let mut changed = bundle();
    changed.files.insert(
        "buttons/lamp.yaml".into(),
        b"id: lamp\nactions: [{connector: mock, action: toggle, params: {key: camera}}]\n".to_vec(),
    );
    let (review, config) = prepare(&ws, &approval.request, Some(changed)).unwrap();
    assert!(install(&mut ws, &approval, "tests", review, config).is_err());
    assert!(ws.config().buttons.is_empty());
}
