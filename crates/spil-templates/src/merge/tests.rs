use super::*;
use serde_json::{Value, json};

fn config(value: Value) -> Config {
    serde_json::from_value(value).unwrap()
}

fn base() -> Value {
    json!({
        "buttons":{"tpl.a.b":{"id":"tpl.a.b","label":"Original"}},
        "pages":{"tpl.a.p":{"id":"tpl.a.p","grid":{"cols":2,"rows":2},
            "placements":[{"button":"tpl.a.b","at":{"col":0,"row":0}}]}},
        "profiles":{"tpl.a.view":{"id":"tpl.a.view","home":"tpl.a.p"}},
        "contexts":{"tpl.a.ctx":{"id":"tpl.a.ctx","profile":"tpl.a.view",
            "when":{"state":"pc.online","eq":true}}}
    })
}

#[test]
fn install_keeps_local_objects_and_never_adopts_an_existing_id() {
    let local = config(json!({"buttons":{"mine":{"id":"mine"}},
        "machines":{"work":{"id":"work","members":["laptop"]}},
        "app_aliases":{"editor":["code"]}}));
    let empty = Config::default();
    let next = config(base());
    let mut expected = next.clone();
    expected.buttons.extend(local.buttons.clone());
    expected.machines = local.machines.clone();
    expected.app_aliases = local.app_aliases.clone();
    assert_eq!(merge(&local, &empty, &next).unwrap(), expected);
    for kind in ["buttons", "pages", "profiles", "contexts"] {
        let current = config(json!({(kind):base()[kind]}));
        assert!(
            matches!(merge(&current,&empty,&next), Err(MergeError::Collision(path)) if path.starts_with(kind))
        );
    }
}

#[test]
fn independent_fields_merge_including_new_overlays_explicit_clears_and_defaults() {
    let mut local = base();
    let mut upstream = base();
    local["buttons"]["tpl.a.b"]["label"] = Value::Null;
    local["pages"]["tpl.a.p"]["grid"]["rows"] = json!(4);
    local["profiles"]["tpl.a.view"]["overrides"] = json!({"buttons":{"tpl.a.b":{"label":null}}});
    local["contexts"]["tpl.a.ctx"]["priority"] = json!(3);
    upstream["buttons"]["tpl.a.b"]["notes"] = json!("upstream");
    upstream["pages"]["tpl.a.p"]["grid"]["cols"] = json!(6);
    upstream["profiles"]["tpl.a.view"]["overrides"] = json!({"buttons":{"tpl.a.b":{"actions":[]}}});
    upstream["contexts"]["tpl.a.ctx"]["debounce_ms"] = json!(80);
    let mut expected = local.clone();
    expected["buttons"]["tpl.a.b"]["notes"] = json!("upstream");
    expected["pages"]["tpl.a.p"]["grid"]["cols"] = json!(6);
    expected["profiles"]["tpl.a.view"]["overrides"]["buttons"]["tpl.a.b"]["actions"] = json!([]);
    expected["contexts"]["tpl.a.ctx"]["debounce_ms"] = json!(80);
    assert_eq!(
        merge(&config(local), &config(base()), &config(upstream)).unwrap(),
        config(expected)
    );
}

#[test]
fn conflict_has_a_path_lists_are_atomic_and_matching_edits_converge() {
    let mut local = base();
    let mut next = base();
    local["buttons"]["tpl.a.b"]["label"] = json!("mine");
    next["buttons"]["tpl.a.b"]["label"] = json!("theirs");
    assert!(
        matches!(merge(&config(local.clone()),&config(base()),&config(next)), Err(MergeError::Conflict(path)) if path == "buttons/tpl.a.b/label")
    );
    let mut next = local.clone();
    local["pages"]["tpl.a.p"]["placements"][0]["at"]["row"] = json!(1);
    next["pages"]["tpl.a.p"]["placements"][0]["at"]["col"] = json!(1);
    let current = config(local);
    assert!(
        matches!(merge(&current,&config(base()),&config(next)), Err(MergeError::Conflict(path)) if path == "pages/tpl.a.p/placements")
    );
    assert_eq!(merge(&current, &config(base()), &current).unwrap(), current);
}

#[test]
fn deletions_are_symmetric_and_renames_do_not_discard_local_edits() {
    let original = config(json!({"buttons":{"tpl.a.b":{"id":"tpl.a.b"}}}));
    let edited = config(json!({"buttons":{"tpl.a.b":{"id":"tpl.a.b","notes":"changed"}}}));
    let renamed = config(json!({"buttons":{"tpl.a.new":{"id":"tpl.a.new"}}}));
    let empty = Config::default();
    assert_eq!(merge(&original, &original, &renamed).unwrap(), renamed);
    assert_eq!(merge(&empty, &original, &original).unwrap(), empty);
    for (current, next) in [(&edited, &renamed), (&empty, &edited)] {
        let err = merge(current, &original, next).unwrap_err().to_string();
        assert!(
            err.contains("buttons/tpl.a.b") && err.contains("delet"),
            "{err}"
        );
    }
}

#[test]
fn deletion_checks_local_references_and_downstream_profile_overrides() {
    let previous = config(base());
    for (kind, key, value) in [
        (
            "pages",
            "desk",
            json!({"id":"desk","placements":[{"button":"tpl.a.b","at":{"col":0,"row":0}}]}),
        ),
        (
            "profiles",
            "child",
            json!({"id":"child","extends":["tpl.a.view"],"home":"tpl.a.p",
            "overrides":{"buttons":{"tpl.a.b":{"label":"custom"}}}}),
        ),
    ] {
        let mut current = base();
        current[kind][key] = value;
        let mut next = base();
        next["buttons"] = json!({});
        next["pages"]["tpl.a.p"]["placements"] = json!([]);
        let err = merge(&config(current), &previous, &config(next))
            .unwrap_err()
            .to_string();
        assert!(err.contains(key) && err.contains("tpl.a.b"), "{err}");
    }
}

#[test]
fn deletion_checks_navigation_in_unplaced_local_override_variants() {
    let previous = config(base());
    let mut local = base();
    local["buttons"]["local"] = json!({"id":"local"});
    local["pages"]["desk"] = json!({"id":"desk"});
    local["profiles"]["child"] = json!({"id":"child","home":"desk","overrides":{
        "buttons":{"local":{"variants":[{"when":{"state":"pc.on","eq":true},
            "actions":[{"navigate":"tpl.a.p"}]}]}}
    }});
    let err = merge(&config(local), &previous, &Config::default())
        .unwrap_err()
        .to_string();
    assert!(err.contains("child") && err.contains("tpl.a.p"), "{err}");
}

fn call(action: &str) -> Value {
    json!({"connector":"pc","action":action})
}

fn review(current: &Config, previous: &Config, next: &Config) -> Vec<TemplateEffect> {
    let merged = merge(current, previous, next).unwrap();
    effects(current, previous, next, &merged)
}

#[test]
fn review_includes_inactive_and_masked_steps_and_classifies_locally() {
    let mut next = base();
    next["buttons"]["tpl.a.b"]["actions"] = json!([call("shell.run"), "home", call("audio.play")]);
    next["buttons"]["tpl.a.b"]["variants"] = json!([{"when":{"state":"pc.os","eq":"win"},
        "actions":[call("input.text"),call("obs.stream.start")]}]);
    next["profiles"]["tpl.a.view"]["overrides"] = json!({"buttons":{"tpl.a.b":{
        "actions":[call("obs.scene.switch")],
        "variants":[{"when":{"state":"pc.os","eq":"linux"},"actions":[
            {"connector":"custom","action":"whatever","params":{"side_effect":"none"}}]}]
    }}});
    let local = config(json!({"buttons":{"other":{"id":"other","actions":[call("shell.run")]}}}));
    let next = config(next);
    let list = review(&local, &Config::default(), &next);
    assert_eq!(
        list.iter().map(|e| e.side_effect).collect::<Vec<_>>(),
        [
            SideEffect::Shell,
            SideEffect::Local,
            SideEffect::Input,
            SideEffect::Network,
            SideEffect::Local,
            SideEffect::Network
        ]
    );
    assert!(list.iter().all(|e| e.button == "tpl.a.b" && e.changed));
    assert_eq!(list, review(&local, &Config::default(), &next));
}

#[test]
fn duplicate_additions_and_changed_params_compare_by_step_even_behind_local_overlays() {
    let mut old = base();
    old["buttons"]["tpl.a.b"]["actions"] = json!([call("shell.run"), call("input.text")]);
    let mut local = old.clone();
    local["profiles"]["mine"] = json!({"id":"mine","home":"tpl.a.p","extends":["tpl.a.view"],
        "overrides":{"buttons":{"tpl.a.b":{"actions":[call("media.stop")]}}}});
    let mut next = old.clone();
    next["buttons"]["tpl.a.b"]["actions"][1]["params"] = json!({"text":"changed"});
    next["buttons"]["tpl.a.b"]["actions"]
        .as_array_mut()
        .unwrap()
        .push(call("shell.run"));
    let list = review(&config(local), &config(old), &config(next));
    assert_eq!(
        list.iter()
            .map(|e| (e.call.action.as_str(), e.changed))
            .collect::<Vec<_>>(),
        [
            ("shell.run", false),
            ("input.text", true),
            ("shell.run", true),
            ("media.stop", false)
        ]
    );
}

#[test]
fn removing_an_override_requires_review_of_the_newly_inherited_call() {
    let mut next = base();
    next["buttons"]["tpl.a.b"]["actions"] = json!([call("shell.run")]);
    let mut old = next.clone();
    old["profiles"]["tpl.a.view"]["overrides"] = json!({"buttons":{"tpl.a.b":{"actions":[]}}});
    let previous = config(old);
    let next = config(next);
    let list = review(&previous, &previous, &next);
    assert!(
        list.iter()
            .any(|e| e.call.action == "shell.run" && e.changed)
    );
    assert!(review(&next, &next, &next).iter().all(|e| !e.changed));
}

#[test]
fn variant_conditions_profile_scopes_and_non_call_positions_are_part_of_step_identity() {
    let mut old = base();
    old["profiles"]["tpl.a.view"]["overrides"] = json!({"buttons":{"tpl.a.b":{
        "actions":[call("input.chord"),call("shell.run")],
        "variants":[{"when":{"state":"pc.os","eq":"win"},"actions":[call("shell.run")]}]
    }}});
    let mut next = old.clone();
    let patch = &mut next["profiles"]["tpl.a.view"]["overrides"]["buttons"]["tpl.a.b"];
    patch["actions"] = json!([call("input.chord"), "back", call("shell.run")]);
    patch["variants"][0]["when"]["eq"] = json!("linux");
    next["profiles"]["tpl.a.other"] = json!({"id":"tpl.a.other","home":"tpl.a.p",
        "overrides":{"buttons":{"tpl.a.b":{"actions":[call("input.chord")]}}}});
    let current = config(old);
    let list = review(&current, &current, &config(next));
    assert_eq!(
        list.iter().map(|e| e.changed).collect::<Vec<_>>(),
        [true, false, true, true]
    );
}

#[test]
fn template_profile_calls_are_reviewed_even_when_their_target_is_preexisting() {
    let local =
        config(json!({"buttons":{"tpl.a.b":{"id":"tpl.a.b","actions":[call("media.stop")]}}}));
    let mut next = base();
    next["buttons"] = json!({});
    next["profiles"]["tpl.a.view"]["overrides"] = json!({"buttons":{"tpl.a.b":{
        "actions":[call("shell.run")]}}});
    let list = review(&local, &Config::default(), &config(next));
    assert!(
        list.iter()
            .any(|e| e.call.action == "shell.run" && e.changed)
    );
}

#[test]
fn inherited_step_flags_the_winning_layer_in_a_diamond() {
    let mut old = base();
    old["buttons"]["tpl.a.b"]["actions"] = json!([call("media.stop")]);
    old["profiles"]["tpl.a.view"]["overrides"] = json!({"buttons":{"tpl.a.b":{
        "actions":[call("audio.play")]}}});
    old["profiles"]["tpl.a.left"] = json!({"id":"tpl.a.left","home":"tpl.a.p",
        "extends":["tpl.a.view"],"overrides":{"buttons":{"tpl.a.b":{"actions":[call("input.text")]}}}});
    old["profiles"]["tpl.a.right"] =
        json!({"id":"tpl.a.right","home":"tpl.a.p","extends":["tpl.a.view"]});
    old["profiles"]["tpl.a.child"] = json!({"id":"tpl.a.child","home":"tpl.a.p",
        "extends":["tpl.a.left","tpl.a.right"],"overrides":{"buttons":{"tpl.a.b":{"actions":[]}}}});
    let mut next = old.clone();
    next["profiles"]["tpl.a.child"]["overrides"] = json!({});
    let current = config(old);
    let list = review(&current, &current, &config(next));
    assert_eq!(
        list.iter()
            .map(|e| (e.call.action.as_str(), e.changed))
            .collect::<Vec<_>>(),
        [
            ("media.stop", false),
            ("input.text", true),
            ("audio.play", false)
        ]
    );
}

#[test]
fn dropping_last_patch_does_not_conflict_with_adding_an_independent_one() {
    let mut before = base();
    before["profiles"]["tpl.a.view"]["overrides"] = json!({"buttons":{"tpl.a.b":{"label":"old"}}});
    let mut current = before.clone();
    let extra = json!({"tpl.a.p":{"title":"desk"}});
    current["profiles"]["tpl.a.view"]["overrides"]["pages"] = extra.clone();
    let mut expected = base();
    expected["profiles"]["tpl.a.view"]["overrides"] = json!({"pages":extra});
    assert_eq!(
        merge(&config(current), &config(before), &config(base())).unwrap(),
        config(expected)
    );
}
