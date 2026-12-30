use super::*;
use crate::id::ID_MAX_LEN;
use crate::profile::flatten;
use serde_json::{Value, json};

const HASH: &str = "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

fn config(value: Value) -> Config {
    serde_json::from_value(value).unwrap()
}

#[test]
fn qualifies_the_graph_and_preserves_calls_state_and_display_data() {
    let call = json!({"connector":"desk", "action":"audio.play",
        "params":{"sound":{"asset":HASH}, "navigate":"main", "button":"go.live"}});
    let when = json!({"state":"desk.focused_app", "eq":"main"});
    let input = config(json!({
        "buttons":{"go.live":{"id":"go.live","icon":{"asset":HASH},
            "label":["main",{"state":"desk.focused_app"}],"active_when":when,
            "actions":[call, {"navigate":"main"}, "back", {"delay_ms":2}, "home"],
            "variants":[{"when":when,"actions":[{"navigate":"main"}]}]}},
        "pages":{"main":{"id":"main","title":"main","placements":[
            {"button":"go.live","at":{"col":0,"row":1}}]},"dock":{"id":"dock"}},
        "profiles":{"desk":{"id":"desk","home":"main","pages":["main"],"dock":"dock"}},
        "contexts":{"live":{"id":"live","profile":"desk","when":when}}
    }));
    let before = input.clone();
    let out = namespace(&input, "my-kit").unwrap();
    assert_eq!(input, before);
    assert_eq!(
        out,
        config(json!({
            "buttons":{"tpl.my-kit.go.live":{"id":"tpl.my-kit.go.live","icon":{"asset":HASH},
                "label":["main",{"state":"desk.focused_app"}],"active_when":when,
                "actions":[call, {"navigate":"tpl.my-kit.main"}, "back", {"delay_ms":2}, "home"],
                "variants":[{"when":when,"actions":[{"navigate":"tpl.my-kit.main"}]}]}},
            "pages":{"tpl.my-kit.main":{"id":"tpl.my-kit.main","title":"main","placements":[
                {"button":"tpl.my-kit.go.live","at":{"col":0,"row":1}}]},
                "tpl.my-kit.dock":{"id":"tpl.my-kit.dock"}},
            "profiles":{"tpl.my-kit.desk":{"id":"tpl.my-kit.desk","home":"tpl.my-kit.main",
                "pages":["tpl.my-kit.main"],"dock":"tpl.my-kit.dock"}},
            "contexts":{"tpl.my-kit.live":{"id":"tpl.my-kit.live","profile":"tpl.my-kit.desk","when":when}}
        }))
    );
    out.validate().unwrap();
}

#[test]
fn inherited_edits_still_apply_including_removals_and_explicit_clears() {
    let when = json!({"state":"pc.os","eq":"linux"});
    let call = json!({"connector":"pc","action":"test","params":{
        "navigate":"more","nested":{"button":"go","id":"main"},"url":"https://example.com"}});
    let input = config(json!({
        "buttons":{"go":{"id":"go","icon":{"glyph":"go"},"label":"go"},
            "old":{"id":"old"}},
        "pages":{"main":{"id":"main","placements":[{"button":"old","at":{"col":1,"row":1}}]},
            "more":{"id":"more"},"unused":{"id":"unused"}},
        "profiles":{
            "base":{"id":"base","home":"main","pages":["more","unused"]},
            "child":{"id":"child","extends":["base"],"home":"main","overrides":{
                "buttons":{"old":{"remove":true},"go":{"icon":null,"label":null,
                    "actions":[{"navigate":"more"},call],
                    "variants":[{"when":when,"actions":[call,{"navigate":"main"}]}]}},
                "pages":{"unused":{"remove":true},"main":{"placements":[
                    {"button":"go","at":{"col":0,"row":1}}]}}
            }}
        }
    }));
    let out = namespace(&input, "kit").unwrap();
    out.validate().unwrap();
    let id = "tpl.kit.child".parse().unwrap();
    let view = serde_json::to_value(flatten(&out, &id).unwrap()).unwrap();
    assert_eq!(
        view["profiles"]["tpl.kit.child"]["pages"],
        json!(["tpl.kit.main", "tpl.kit.more"])
    );
    assert_eq!(
        view["pages"]["tpl.kit.main"]["placements"][0]["button"],
        "tpl.kit.go"
    );
    assert_eq!(
        view["buttons"],
        json!({"tpl.kit.go":{
            "id":"tpl.kit.go", "actions":[{"navigate":"tpl.kit.more"},call],
            "variants":[{"when":when,"actions":[call,{"navigate":"tpl.kit.main"}]}]
        }})
    );
}

#[test]
fn rejects_hub_owned_sections_individually() {
    for (section, value) in [
        ("machines", json!({"pc":{"id":"pc","members":[]}})),
        (
            "connectors",
            json!({"lamp":{"type":"external","id":"lamp","token":{"secret":"key"}}}),
        ),
        ("app_aliases", json!({"game":["game.exe"]})),
    ] {
        let input = config(json!({(section):value}));
        assert!(
            matches!(namespace(&input, "kit"), Err(NamespaceError::UnsupportedSection(s)) if s == section)
        );
    }
}

#[test]
fn hash_only_applies_to_base_and_overridden_icons_and_sounds_even_in_variants() {
    for source in [
        json!("assets/file.png"),
        json!("https://example.org/file.wav"),
        json!({"url":"https://example.org/file.wav","sha256":HASH}),
        json!({"path":"assets/file.png","sha256":HASH}),
    ] {
        let play = json!({"connector":"pc","action":"audio.play","params":{"sound":source}});
        for edit in [
            json!({"icon":source}),
            json!({"actions":[play]}),
            json!({"variants":[{"when":{"state":"pc.os","exists":true},"actions":[play]}]}),
        ] {
            let mut button = edit.clone();
            button["id"] = json!("go");
            for input in [
                config(json!({"buttons":{"go":button}})),
                config(
                    json!({"buttons":{"go":{"id":"go"}}, "pages":{"main":{"id":"main"}},
                    "profiles":{"p":{"id":"p","home":"main","overrides":{"buttons":{"go":edit}}}}}),
                ),
            ] {
                assert!(
                    matches!(
                        namespace(&input, "kit"),
                        Err(NamespaceError::AssetRequiresHash { .. })
                    ),
                    "{edit}"
                );
            }
        }
    }
}

#[test]
fn rejects_bad_names_even_without_objects_and_checks_the_final_id_budget() {
    for name in ["", "Desk", "a.b", "-a", "a/b", &"x".repeat(ID_MAX_LEN)] {
        assert!(
            matches!(
                namespace(&Config::default(), name),
                Err(NamespaceError::InvalidName)
            ),
            "{name}"
        );
    }
    let page = |id: &str| config(json!({"pages":{(id):{"id":id}}}));
    let limit = "x".repeat(ID_MAX_LEN - "tpl.kit.".len());
    assert!(namespace(&page(&limit), "kit").is_ok());
    assert!(matches!(
        namespace(&page(&format!("{limit}x")), "kit"),
        Err(NamespaceError::InvalidId(_))
    ));
}

#[test]
fn rejects_overlong_references_including_private_overrides() {
    let long = "x".repeat(ID_MAX_LEN);
    for input in [
        json!({"contexts":{"c":{"id":"c","profile":long,"when":{"state":"pc.os","exists":true}}}}),
        json!({"profiles":{"p":{"id":"p","home":"main","overrides":{"buttons":{(long.clone()):{"remove":true}}}}}}),
        json!({"profiles":{"p":{"id":"p","home":"main","overrides":{"buttons":{"go":{"actions":[{"navigate":long}]}}}}}}),
    ] {
        assert!(matches!(
            namespace(&config(input), "kit"),
            Err(NamespaceError::InvalidId(_))
        ));
    }
}

#[test]
fn never_silently_rekeys_an_inconsistent_definition() {
    let input = config(json!({"buttons":{"a":{"id":"b"},"b":{"id":"b"}}}));
    assert!(matches!(
        namespace(&input, "kit"),
        Err(NamespaceError::IdMismatch { .. })
    ));
}

#[test]
fn malformed_sound_values_cannot_pass_as_hash_references() {
    for sound in [
        json!("sha256:short"),
        json!({"asset":HASH,"path":"assets/a.wav"}),
    ] {
        let input = config(json!({"buttons":{"go":{"id":"go","actions":[
            {"connector":"pc","action":"audio.play","params":{"sound":sound}}
        ]}}}));
        assert!(matches!(
            namespace(&input, "kit"),
            Err(NamespaceError::AssetRequiresHash { field: "sound", .. })
        ));
    }
}
