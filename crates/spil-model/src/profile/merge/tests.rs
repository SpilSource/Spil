use serde_json::{Value, json};

use super::*;
use crate::button::Icon;

fn config() -> Value {
    json!({
        "buttons": {
            "go": {"id": "go", "label": "Go", "notes": "original", "icon": {"glyph": "arrow"},
                "actions": [{"navigate": "tools"}], "press_policy": "queue",
                "available_when": {"state": "pc.online", "eq": true}},
            "exit": {"id": "exit", "actions": ["back"]},
            "private": {"id": "private", "actions": [{"navigate": "admin"}]}
        },
        "pages": {
            "main": {"id": "main", "title": "Main", "notes": "original",
                "grid": {"cols": 2, "rows": 1},
                "placements": [{"button": "go", "at": {"col": 1, "row": 0}}]},
            "tools": {"id": "tools"},
            "bar": {"id": "bar", "placements": [{"button": "exit", "at": {"col": 0, "row": 0}}]},
            "game": {"id": "game"},
            "admin": {"id": "admin", "placements": [{"button": "private", "at": {"col": 0, "row": 0}}]}
        },
        "profiles": {
            "base": {"id": "base", "home": "main", "pages": ["tools"], "dock": "bar"},
            "desk": {"id": "desk", "home": "game", "extends": ["base"], "unavailable": "hide"}
        }
    })
}

fn desk(value: Value) -> Result<Value, MergeError> {
    let authored: Config = serde_json::from_value(value).unwrap();
    let view = flatten(&authored, &"desk".parse().unwrap())?;
    Ok(serde_json::to_value(view).unwrap())
}

#[test]
fn shared_ancestors_apply_once_and_later_explicit_fields_win() {
    let mut v = config();
    v["profiles"]["base"]["overrides"] = json!({
        "buttons": {"go": {"label": "Base", "notes": "base"}},
        "pages": {"main": {"title": "Base"}}
    });
    v["profiles"]["left"] = json!({"id": "left", "home": "main", "extends": ["base"],
        "overrides": {"buttons": {"go": {"label": "Left", "notes": "left"}}}});
    v["profiles"]["right"] = json!({"id": "right", "home": "tools", "extends": ["base"],
        "overrides": {"buttons": {"go": {"notes": "right"}}}});
    v["profiles"]["desk"]["extends"] = json!(["left", "right"]);
    v["profiles"]["desk"]["overrides"] = json!({"pages": {"main": {"title": "Desk"}}});
    let authored: Config = serde_json::from_value(v.clone()).unwrap();
    let id = "desk".parse().unwrap();
    let view = flatten(&authored, &id).unwrap();
    let out = serde_json::to_value(&view).unwrap();
    assert_eq!(
        out["profiles"]["desk"],
        json!({
            "id": "desk", "home": "game", "pages": ["main", "tools", "game"],
            "dock": "bar", "unavailable": "hide"
        })
    );
    assert_eq!(out["profiles"]["base"], v["profiles"]["base"]);
    assert_eq!(out["buttons"]["go"]["label"], "Left");
    assert_eq!(out["buttons"]["go"]["notes"], "right");
    assert_eq!(
        out["buttons"]["go"]["actions"],
        v["buttons"]["go"]["actions"]
    );
    assert_eq!(out["pages"]["main"]["title"], "Desk");
    assert!(out["pages"].get("admin").is_none());
    assert!(out["buttons"].get("private").is_none());
    assert_eq!(serde_json::to_value(authored).unwrap(), v);
    assert_eq!(flatten(&view, &id).unwrap(), view);
}

#[test]
fn last_declared_dock_wins_and_dock_alone_does_not_grant_navigation() {
    let mut v = config();
    v["profiles"]["other"] = json!({"id": "other", "home": "tools", "dock": "admin"});
    v["profiles"]["desk"]["extends"] = json!(["base", "other"]);
    assert_eq!(
        desk(v.clone()).unwrap_err(),
        MergeError::InvalidNavigation {
            button: "private".parse().unwrap(),
            page: "admin".parse().unwrap(),
        }
    );
    v["profiles"]["desk"]["pages"] = json!(["admin"]);
    let out = desk(v.clone()).unwrap();
    assert_eq!(out["profiles"]["desk"]["dock"], "admin");
    assert!(out["pages"].get("bar").is_none());
    v["profiles"]["desk"]["dock"] = json!("bar");
    assert_eq!(desk(v).unwrap()["profiles"]["desk"]["dock"], "bar");
}

#[test]
fn cycle_detection_is_scoped_to_the_selected_profile() {
    let mut v = config();
    v["profiles"]["base"]["extends"] = json!(["desk"]);
    v["profiles"]["solo"] = json!({"id":"solo", "home":"game"});
    let authored: Config = serde_json::from_value(v).unwrap();
    let id = "desk".parse().unwrap();
    assert_eq!(flatten(&authored, &id), Err(MergeError::Cycle(id)));
    let solo = flatten(&authored, &"solo".parse().unwrap()).unwrap();
    assert_eq!(solo.pages.len(), 1);
    assert!(solo.buttons.is_empty());
}

#[test]
fn typed_replacements_and_explicit_nulls_survive_yaml_and_json() {
    let mut v = config();
    v["profiles"]["desk"]["overrides"] = json!({
        "pages": {"main": {"title": null, "notes": "local", "grid": null,
            "placements": [{"button":"go", "at":{"col":9,"row":8}}]}},
        "buttons": {"go": {"notes": null, "icon": null, "available_when": null,
            "label": [{"state":"pc.app"}, " now"], "active_when": {"state":"pc.app", "exists":true},
            "press_policy": "ignore", "actions": [],
            "variants": [{"when":{"state":"pc.os","eq":"linux"}, "actions":["home"]}]}}
    });
    let authored: Config = serde_json::from_value(v.clone()).unwrap();
    let yaml = serde_saphyr::to_string(&authored).unwrap();
    let parsed: Config = serde_saphyr::from_str(&yaml).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), v);
    let out = desk(v).unwrap();
    assert_eq!(
        out["pages"]["main"],
        json!({"id":"main","notes":"local",
        "placements":[{"button":"go","at":{"col":9,"row":8}}]})
    );
    assert_eq!(
        out["buttons"]["go"],
        json!({"id":"go",
        "label":[{"state":"pc.app"}, " now"],"active_when":{"state":"pc.app","exists":true},
        "variants":[{"when":{"state":"pc.os","eq":"linux"},"actions":["home"]}]})
    );
}

#[test]
fn removals_drop_members_and_inherited_placements() {
    let mut v = config();
    v["profiles"]["desk"]["overrides"] = json!({
        "pages": {"tools": {"remove": true}},
        "buttons": {"go": {"remove": true}}
    });
    let out = desk(v).unwrap();
    assert_eq!(out["profiles"]["desk"]["pages"], json!(["main", "game"]));
    assert!(out["pages"].get("tools").is_none());
    assert!(out["pages"]["main"].get("placements").is_none());
    assert!(out["buttons"].get("go").is_none());
    assert_eq!(out["buttons"]["exit"]["actions"], json!(["back"]));
}

#[test]
fn rejects_unknown_references_cycles_and_ambiguous_removals() {
    for bad in [
        json!({"extends": ["missing"]}),
        json!({"extends": ["desk"]}),
        json!({"home": "missing"}),
        json!({"pages": ["missing"]}),
        json!({"dock": "missing"}),
        json!({"overrides": {"buttons": {"missing": {"remove":true}}}}),
        json!({"overrides": {"pages": {"missing": {"title":"x"}}}}),
        json!({"overrides": {"pages": {"admin": {"title":"x"}}}}),
        json!({"overrides": {"pages": {"game": {"remove":true}}}}),
        json!({"overrides": {"pages": {"bar": {"remove":true}}}}),
        json!({"overrides": {"pages": {"main": {"remove":true,"title":null}}}}),
        json!({"overrides": {"buttons": {"go": {"remove":true,"actions":[]}}}}),
    ] {
        let mut v = config();
        v["profiles"]["desk"]
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        assert!(desk(v).is_err(), "{bad}");
    }
}

#[test]
fn validates_effective_placements_and_navigation_including_dock_variants() {
    for bad in [
        json!({"pages": {"main": {"grid": {"cols":1, "rows":1}}}}),
        json!({"pages": {"main": {"placements":[
            {"button":"go","at":{"col":0,"row":0}}, {"button":"exit","at":{"col":0,"row":0}}
        ]}}}),
        json!({"pages": {"bar": {"placements":[{"button":"missing","at":{"col":0,"row":0}}]}}}),
        json!({"buttons":{"go":{"remove":true}}, "pages": {"main": {
            "placements":[{"button":"go","at":{"col":0,"row":0}}]}}}),
        json!({"pages": {"tools": {"remove":true}}}),
        json!({"buttons": {"go": {"actions":[{"navigate":"missing"}]}}}),
        json!({"buttons": {"exit": {"variants":[
            {"when":{"state":"pc.os","eq":"linux"}, "actions":[{"navigate":"admin"}]}
        ]}}}),
    ] {
        let mut v = config();
        v["profiles"]["desk"]["overrides"] = bad.clone();
        assert!(desk(v).is_err(), "{bad}");
    }
}

#[test]
fn rejects_typos_and_invalid_typed_overrides() {
    for bad in [
        json!({"page": {}}),
        json!({"pages": {"Bad ID": {}}}),
        json!({"pages": {"a": {"id":"b"}}}),
        json!({"buttons": {"a": {"active_when":"pc.online"}}}),
        json!({"buttons": {"a": {"variants":null}}}),
        json!({"buttons": {"a": {"actions":[{"action":"play"}]}}}),
        json!({"buttons": {"a": {"icon":{"glyph":"Bad ID"}}}}),
    ] {
        assert!(
            serde_json::from_value::<ProfileOverlay>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn visits_authored_icons_and_calls_including_variants() {
    let mut overlay: ProfileOverlay = serde_json::from_value(json!({"buttons": {
        "a":{"actions":["back", {"action":"one","connector":"pc"}], "icon":"assets/icon.png",
            "variants":[{"when":{"state":"pc.os","eq":"linux"},
                "actions":[{"action":"two","connector":"pc"},"home"]}]},
        "b":{"icon":null, "actions":[{"action":"three","connector":"pc"}]}
    }}))
    .unwrap();
    assert!(!overlay.is_empty());
    assert_eq!(
        overlay
            .invocations()
            .map(|(id, call)| (id.as_str(), call.action.as_str()))
            .collect::<Vec<_>>(),
        [("a", "one"), ("a", "two"), ("b", "three")]
    );
    for (_, call) in overlay.invocations_mut() {
        call.params.insert("resolved".into(), json!(true));
    }
    assert!(
        overlay
            .invocations()
            .all(|(_, call)| call.params["resolved"] == true)
    );
    let icons: Vec<_> = overlay.icons().collect();
    assert!(matches!(icons.as_slice(), [(id, Icon::Asset(_))] if id.as_str() == "a"));
    for (_, icon) in overlay.icons_mut() {
        *icon = Icon::Glyph("mic".parse().unwrap());
    }
    assert_eq!(
        serde_json::to_value(overlay).unwrap()["buttons"]["a"]["icon"],
        json!({"glyph":"mic"})
    );
}
