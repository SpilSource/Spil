use super::*;
use serde_json::{Value, json};

fn project() -> Value {
    json!({
        "profiles": {
            "base": {"id":"base","home":"main","dock":"bar"},
            "desk": {"id":"desk","extends":["base"],"home":"main",
                "overrides":{"buttons":{"toggle":{"label":"Effective"}}}},
            "other": {"id":"other","home":"personal"}
        },
        "pages": {
            "main":{"id":"main","placements":[{"button":"toggle","at":{"col":0,"row":0}}]},
            "bar":{"id":"bar","placements":[{"button":"return","at":{"col":0,"row":0}}]},
            "personal":{"id":"personal","placements":[{"button":"unused","at":{"col":0,"row":0}}]}
        },
        "buttons": {
            "toggle":{"id":"toggle","label":"Original"},
            "return":{"id":"return","actions":["home"]},
            "unused":{"id":"unused","icon":{"path":"assets/private.png"}}
        },
        "connectors":{"local":{"type":"external","id":"local","token":{"secret":"private"}}},
        "contexts":{"work":{"id":"work","profile":"other","when":{"state":"mock.mic","eq":true}}}
    })
}

fn run(source: Value, id: &str, name: &str) -> Result<BTreeMap<String, String>, ExportError> {
    let config: Config = serde_json::from_value(source).unwrap();
    export(&config, &ProfileId::new(id).unwrap(), name)
}

fn yaml(text: &str) -> Value {
    serde_saphyr::from_str(text).unwrap()
}

#[test]
fn exports_only_the_effective_layout_and_bindings() {
    let files = run(project(), "desk", "demo").unwrap();
    assert_eq!(
        files.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "buttons/return.yaml",
            "buttons/toggle.yaml",
            "pages/bar.yaml",
            "pages/main.yaml",
            "profiles/desk.yaml",
            "template.yaml"
        ]
    );
    assert_eq!(
        yaml(&files["profiles/desk.yaml"]),
        json!({"id":"desk","home":"main","pages":["main"],"dock":"bar"})
    );
    assert_eq!(yaml(&files["buttons/toggle.yaml"])["label"], "Effective");
    assert_eq!(
        yaml(&files["template.yaml"]),
        json!({"name":"demo","version":"1.0.0","connectors":{},"inputs":{}})
    );
}

#[test]
fn strips_installed_ids_and_references_but_not_free_text_or_connector_ids() {
    let source = json!({
        "profiles":{"tpl.old.work":{"id":"tpl.old.work","home":"tpl.old.main","dock":"tpl.old.bar"}},
        "pages":{"tpl.old.main":{"id":"tpl.old.main"},
                 "tpl.old.bar":{"id":"tpl.old.bar","placements":[
                    {"button":"tpl.old.go.back","at":{"row":0,"col":0}}]}},
        "buttons":{"tpl.old.go.back":{"id":"tpl.old.go.back","label":"tpl.old.main",
            "actions":[{"navigate":"tpl.old.main"},{"connector":"tpl.old.mock","action":"test"}],
            "variants":[{"when":{"state":"mock.mic","eq":true},"actions":[{"navigate":"tpl.old.main"}]}]}}
    });
    let files = run(source, "tpl.old.work", "new").unwrap();
    assert_eq!(
        yaml(&files["profiles/work.yaml"]),
        json!({"id":"work","home":"main","pages":["main"],"dock":"bar"})
    );
    assert_eq!(
        yaml(&files["pages/bar.yaml"])["placements"][0]["button"],
        "go.back"
    );
    let button = yaml(&files["buttons/go.back.yaml"]);
    assert_eq!(button["id"], "go.back");
    assert_eq!(button["label"], "tpl.old.main");
    assert_eq!(button["actions"][0]["navigate"], "main");
    assert_eq!(button["actions"][1]["connector"], "tpl.old.mock");
    assert_eq!(button["variants"][0]["actions"][0]["navigate"], "main");
}

fn resolve(value: &mut Value, inputs: &Value) {
    match value {
        Value::Object(map) if map.len() == 1 && map.contains_key("input") => {
            let id = map["input"].as_str().unwrap();
            *value = inputs[id].get("default").unwrap().clone();
        }
        Value::Object(map) => map.values_mut().for_each(|v| resolve(v, inputs)),
        Value::Array(list) => list.iter_mut().for_each(|v| resolve(v, inputs)),
        _ => {}
    }
}

#[test]
fn typed_defaults_restore_states_variants_assets_and_parameter_types() {
    let hash = format!("sha256:{}", "a".repeat(64));
    let mut source = project();
    source["buttons"]["return"] = json!({
        "id":"return","label":[{"state":"mock.mic"}," on"],"icon":{"asset":hash},
        "active_when":{"all":[{"not":{"state":"mock.mic","eq":false}}]},
        "available_when":{"state":"mock.camera","exists":true},
        "actions":[{"delay_ms":5},{"connector":"mock","action":"toggle","params":{"key":"mic"}}],
        "variants":[{"when":{"state":"mock.mic","eq":true},"actions":[
            {"connector":"pc","action":"audio.play","params":{
                "sound":{"asset":hash},"volume":0.5,"loop":false,"key":"true","extra":["01",42]}}
        ]}]
    });
    let files = run(source.clone(), "desk", "demo").unwrap();
    let package = crate::Source {
        commit: "a".repeat(40),
        files: files
            .iter()
            .map(|(p, s)| (p.clone(), s.as_bytes().to_vec()))
            .collect(),
    };
    let req = crate::TemplateRequest {
        base: "initial".into(),
        source: "github:user/demo".into(),
        name: "demo".into(),
        commit: package.commit.clone(),
        mode: crate::TemplateMode::Linked,
        inputs: BTreeMap::new(),
    };
    let installed = crate::package::materialize(&Config::default(), &req, package).unwrap();
    assert_eq!(
        json!(installed)["buttons"]["tpl.demo.return"]["icon"],
        json!({"asset":hash})
    );
    assert_eq!(files, run(source.clone(), "desk", "demo").unwrap());
    let manifest = yaml(&files["template.yaml"]);
    let inputs = &manifest["inputs"];
    let mut button = yaml(&files["buttons/return.yaml"]);
    let input = |v: &Value| &inputs[v["input"].as_str().unwrap()];
    let state = &button["label"][0]["state"];
    assert_eq!(input(state), &json!({"type":"state","default":"mock.mic"}));
    assert_eq!(state, &button["active_when"]["all"][0]["not"]["state"]);
    assert_eq!(state, &button["variants"][0]["when"]["state"]);
    assert_eq!(
        input(&button["available_when"]["state"])["default"],
        "mock.camera"
    );
    assert_eq!(button["actions"][0]["delay_ms"], 5);
    assert_eq!(
        input(&button["actions"][1]["params"]["key"]),
        &json!({"type":"string","default":"mic"})
    );
    let params = &button["variants"][0]["actions"][0]["params"];
    assert_eq!(
        input(&params["volume"]),
        &json!({"type":"number","default":0.5})
    );
    assert_eq!(
        input(&params["loop"]),
        &json!({"type":"bool","default":false})
    );
    assert_eq!(
        input(&params["sound"]),
        &json!({"type":"asset","default":{"asset":hash}})
    );
    assert_eq!(params["sound"], button["icon"]);
    resolve(&mut button, inputs);
    assert_eq!(button, source["buttons"]["return"]);
}

#[test]
fn rejects_nonportable_or_sensitive_values_without_reporting_them() {
    for params in [
        json!({"headers":{"Authorization":"private"}}),
        json!({"body":[{"api_key":"private"}]}),
        json!({"accessToken":"private"}),
        json!({"nested":{"secret":"private"}}),
        json!({"sound":"assets/private.wav"}),
        json!({"sound":"../private.wav"}),
        json!({"sound":"C:\\private.wav"}),
        json!({"sound":"https://example.org/private.mp3"}),
        json!({"sound":{"path":"assets/private.wav","sha256":format!("sha256:{}", "a".repeat(64))}}),
        json!({"sound":{"url":"https://example.org/private.mp3"}}),
        json!({"sound":{"asset":"private"}}),
        json!({"other":{"input":"private"}}),
    ] {
        let mut source = project();
        source["buttons"]["toggle"]["variants"] = json!([{
            "when":{"state":"mock.mic","eq":false},
            "actions":[{"connector":"mock","action":"test","params":params}]
        }]);
        let err = run(source, "desk", "demo").unwrap_err();
        assert!(!format!("{err:?}").contains("private"));
    }
    for icon in [
        json!({"path":"assets/private.png"}),
        json!({"url":"https://example.org/private.png"}),
    ] {
        let mut source = project();
        source["buttons"]["toggle"]["icon"] = icon;
        assert!(run(source, "desk", "demo").is_err());
    }
}

#[test]
fn rejects_unknown_profiles_invalid_names_and_local_id_collisions() {
    assert!(run(project(), "absent", "demo").is_err());
    for name in ["", "../oops", "two.parts", &"a".repeat(127)] {
        assert!(run(project(), "desk", name).is_err());
    }
    let mut source = project();
    source["pages"]["tpl.old.main"] = json!({"id":"tpl.old.main"});
    source["profiles"]["tpl.old.desk"] =
        json!({"id":"tpl.old.desk","home":"tpl.old.main","pages":["main"]});
    assert!(run(source, "tpl.old.desk", "demo").is_err());
}

#[test]
fn example_resolves_to_a_working_mock_toggle() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/example");
    let manifest = yaml(&std::fs::read_to_string(root.join("template.yaml")).unwrap());
    let mut files = spil_config_files::read(&root).unwrap();
    for data in files.values_mut() {
        let mut doc: Value = serde_saphyr::from_slice(data).unwrap();
        resolve(&mut doc, &manifest["inputs"]);
        *data = serde_saphyr::to_string(&doc).unwrap().into_bytes();
    }
    let config = spil_config_files::parse(&files).unwrap();
    let view = spil_model::profile::flatten(&config, &ProfileId::new("desk").unwrap()).unwrap();
    let (_, call) = view.invocations().next().unwrap();
    assert_eq!(call.connector.as_str(), "mock");
    assert_eq!(call.action, "toggle");
    assert_eq!(call.params["key"], "mic");
    assert_eq!(view.state_paths().next().unwrap().to_string(), "mock.mic");
}

#[test]
fn comparison_literals_are_not_reinterpreted_as_bindings() {
    let mut source = project();
    let literal = json!({"state":"not a state","params":{"key":1}});
    source["buttons"]["return"]["active_when"] = json!({"state":"mock.mic","eq":literal});
    let files = run(source, "desk", "demo").unwrap();
    assert_eq!(
        yaml(&files["buttons/return.yaml"])["active_when"]["eq"],
        literal
    );
}

#[test]
fn reserved_references_cannot_be_smuggled_inside_a_comparison() {
    for key in ["secret", "input", "token"] {
        let mut source = project();
        source["buttons"]["return"]["active_when"] =
            json!({"state":"mock.mic","in":[{(key):"private"}]});
        assert!(run(source, "desk", "demo").is_err());
    }
}

#[test]
fn shared_hash_replacements_also_reach_subsequent_buttons() {
    let hash = format!("sha256:{}", "0".repeat(64));
    let mut source = project();
    source["buttons"]["return"]["icon"] = json!({"asset":hash});
    source["buttons"]["toggle"]["actions"] = json!([{
        "connector":"pc","action":"audio.play","params":{"sound":hash}
    }]);
    let files = run(source, "desk", "demo").unwrap();
    let inputs = &yaml(&files["template.yaml"])["inputs"];
    assert_eq!(inputs.as_object().unwrap().len(), 1);
    let sound = &yaml(&files["buttons/toggle.yaml"])["actions"][0]["params"]["sound"];
    assert_eq!(sound, &yaml(&files["buttons/return.yaml"])["icon"]);
    assert_eq!(
        inputs[sound["input"].as_str().unwrap()]["default"]["asset"],
        hash
    );
}
