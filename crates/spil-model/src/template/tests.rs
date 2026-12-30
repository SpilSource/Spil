use super::*;
use serde_json::json;

fn manifest(inputs: Value) -> TemplateManifest {
    serde_json::from_value(json!({"name":"desk-1","version":"1.0.0","inputs":inputs})).unwrap()
}

#[test]
fn yaml_defaults_and_overrides_keep_their_types() {
    let m: TemplateManifest = serde_saphyr::from_str(
        r#"
name: studio
version: 1.2.3-beta.1+build
connectors: {obs: ">=1.2, <2"}
inputs:
  label: {type: string}
  delay: {type: number, min: 0, max: 42, default: 42}
  mute: {type: bool, default: true}
  scene: {type: enum, values: [Intro, Main], default: Main}
  key: {type: state, default: obs.streaming}
  light: {type: entity, domain: light}
  icon: {type: asset, default: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
"#,
    )
    .unwrap();
    let values = m
        .resolve(
            &BTreeMap::from([
                ("label".into(), json!("Studio")),
                ("mute".into(), json!(false)),
                ("light".into(), json!("light.desk")),
            ]),
            &BTreeMap::from([("obs".into(), "1.6.1".into())]),
        )
        .unwrap();
    let yaml = serde_saphyr::to_string(&m).unwrap();
    assert_eq!(
        serde_saphyr::from_str::<TemplateManifest>(&yaml).unwrap(),
        m
    );
    assert_eq!(
        json!(values),
        json!({
            "label": "Studio", "delay": 42, "mute": false, "scene": "Main", "key": "obs.streaming",
            "light": "light.desk", "icon": {"asset":format!("sha256:{}","a".repeat(64))}
        })
    );
}

#[test]
fn declarations_are_closed_and_generate_typed_schema_and_ts() {
    assert!(
        manifest(json!({"icon":{"type":"asset","default":"assets/mic.svg"}}))
            .validate()
            .is_err()
    );
    for spec in [
        json!({"type":"secret"}),
        json!({"type":"string","typo":1}),
        json!({"type":"enum"}),
        json!({"type":"bool","default":"false"}),
        json!({"type":"number","default":null}),
        json!({"type":"asset","default":{"secret":"PRIVATE"}}),
        json!({"type":"asset","default":"https://user:PRIVATE@example.com"}),
    ] {
        let err = serde_json::from_value::<TemplateInput>(spec).unwrap_err();
        assert!(!err.to_string().contains("PRIVATE"));
    }
    let schema = schemars::schema_for!(TemplateManifest).to_value();
    assert_eq!(schema["additionalProperties"], false);
    let variants = schema["$defs"]["TemplateInput"]["oneOf"]
        .as_array()
        .unwrap();
    assert_eq!(variants.len(), 7);
    let ts = TemplateInput::decl(&ts_rs::Config::default());
    for variant in variants {
        assert_eq!(variant["additionalProperties"], false);
        let tag = variant["properties"]["type"]["const"].as_str().unwrap();
        assert!(ts.contains(&format!("\"{tag}\"")), "{ts}");
    }
    assert!(ts.contains("default?: number"), "{ts}");
    assert!(ts.contains("default?: AssetRef"), "{ts}");
}

#[test]
fn manifest_bounds_and_error_redaction() {
    let mut m = manifest(json!({"x":{"type":"string","default":"PRIVATE"}}));
    assert!(!format!("{m:?}").contains("PRIVATE"));
    assert!(!format!("{:?}", m.inputs).contains("PRIVATE"));
    m.validate().unwrap();
    let value = |len| BTreeMap::from([("x".into(), json!("x".repeat(len)))]);
    assert!(m.resolve(&value(4096), &BTreeMap::new()).is_ok());
    assert!(m.resolve(&value(4097), &BTreeMap::new()).is_err());
    m.connectors.insert("obs".into(), "PRIVATE".into());
    let err = m.validate().unwrap_err();
    assert_eq!(err, TemplateError::InvalidRequirement("obs".into()));
    assert!(!err.to_string().contains("PRIVATE"));
    m.connectors.clear();
    m.name = "a".repeat(129);
    assert!(matches!(m.validate(), Err(TemplateError::InvalidName(_))));
    m.name = "a".repeat(128);
    m.validate().unwrap();
    m.inputs = (0..257)
        .map(|i| (i.to_string(), TemplateInput::Bool { default: None }))
        .collect();
    assert!(matches!(m.validate(), Err(TemplateError::Limit(_))));
}

#[test]
fn bounded_substitution_is_atomic() {
    let resolved = BTreeMap::from([("x".into(), json!("x".repeat(4096)))]);
    let mut too_deep = Value::Null;
    for _ in 0..65 {
        too_deep = Value::Array(vec![too_deep]);
    }
    let mut repeated = Value::Array(vec![json!({"input":"x"}); 256]);
    for value in [&mut too_deep, &mut repeated] {
        let original = value.clone();
        assert!(matches!(
            substitute(value, &resolved),
            Err(TemplateError::Limit(_))
        ));
        assert_eq!(*value, original);
    }
}

#[test]
fn rejects_bad_identity_requirements_and_unavailable_connectors() {
    for (name, version) in [("a.b", "1.0.0"), ("Studio", "1.0.0"), ("desk", "1.0")] {
        let m: TemplateManifest =
            serde_json::from_value(json!({"name": name, "version": version})).unwrap();
        assert!(m.resolve(&BTreeMap::new(), &BTreeMap::new()).is_err());
    }
    for (requirement, installed) in [
        ("^1", None),
        ("^1", Some("1.2")),
        ("^1", Some("2.0.0")),
        ("^1", Some("1.4.0-alpha")),
        ("not semver", Some("1.0.0")),
    ] {
        let m: TemplateManifest = serde_json::from_value(json!({
            "name":"desk","version":"1.0.0","connectors":{"obs": requirement}
        }))
        .unwrap();
        let versions = installed
            .map(|v| ("obs".into(), v.into()))
            .into_iter()
            .collect();
        assert!(m.resolve(&BTreeMap::new(), &versions).is_err());
    }
}

#[test]
fn rejects_unknown_missing_and_wrong_inputs_without_echoing_values() {
    let required = manifest(json!({"x":{"type":"string"}}));
    assert!(
        required
            .resolve(&BTreeMap::new(), &BTreeMap::new())
            .is_err()
    );
    assert!(
        manifest(json!({}))
            .resolve(
                &BTreeMap::from([("extra".into(), json!(1))]),
                &BTreeMap::new()
            )
            .is_err()
    );
    for (spec, value) in [
        (json!({"type":"string"}), json!({"secret":"PRIVATE"})),
        (json!({"type":"string","default":"ok"}), Value::Null),
        (json!({"type":"bool"}), json!("false")),
        (json!({"type":"number"}), json!("1")),
        (json!({"type":"number","min":1}), json!(0.99)),
        (json!({"type":"number","max":1}), json!(2)),
        (
            json!({"type":"number","max":9007199254740992.0}),
            json!(9007199254740993_u64),
        ),
        (
            json!({"type":"number","min":9007199254740993_u64}),
            json!(9007199254740992.0),
        ),
        (json!({"type":"enum","values":["A"]}), json!("PRIVATE")),
        (
            json!({"type":"entity","domain":"light"}),
            json!("switch.desk"),
        ),
        (json!({"type":"entity"}), json!("light.desk.extra")),
        (json!({"type":"state"}), json!("PRIVATE")),
        (
            json!({"type":"asset"}),
            json!({"path":"assets/../PRIVATE.png"}),
        ),
        (
            json!({"type":"asset"}),
            json!({"url":"https://user:PRIVATE@example.com"}),
        ),
    ] {
        let m = manifest(json!({"x": spec}));
        let err = m
            .resolve(&BTreeMap::from([("x".into(), value)]), &BTreeMap::new())
            .unwrap_err();
        assert!(!format!("{err:?}").contains("PRIVATE"));
    }
}

#[test]
fn substitution_cannot_create_secret_references() {
    let resolved = BTreeMap::from([
        ("name".into(), json!("PRIVATE")),
        ("ref".into(), json!([{"secret":"PRIVATE"}])),
    ]);
    for mut doc in [json!({"secret":{"input":"name"}}), json!({"input":"ref"})] {
        let err = substitute(&mut doc, &resolved).unwrap_err();
        assert!(!format!("{err:?}").contains("PRIVATE"));
    }
}

#[test]
fn invalid_declarations_fail_even_if_overridden() {
    for spec in [
        json!({"type":"number","min":2,"max":1}),
        json!({"type":"number","min":1,"default":0}),
        json!({"type":"enum","values":[]}),
        json!({"type":"enum","values":["A","A"]}),
        json!({"type":"enum","values":["A"],"default":"B"}),
        json!({"type":"entity","default":"not-an-id"}),
    ] {
        let value = match spec["type"].as_str().unwrap() {
            "number" => json!(1),
            "entity" => json!("light.desk"),
            _ => json!("A"),
        };
        assert!(
            manifest(json!({"x": spec}))
                .resolve(&BTreeMap::from([("x".into(), value)]), &BTreeMap::new())
                .is_err()
        );
    }
}

#[test]
fn substitutes_whole_values_once_without_interpolation() {
    let resolved = BTreeMap::from([
        ("one".into(), json!({"input":"two"})),
        ("two".into(), json!(false)),
    ]);
    let mut doc = json!({
        "label": "text {input: two}", "args": [{"input":"one"}, {"input":"two"}],
        "params": {"input":"two", "muted":{"input":"two"}}
    });
    substitute(&mut doc, &resolved).unwrap();
    assert_eq!(
        doc,
        json!({
            "label":"text {input: two}", "args":[{"input":"two"},false],
            "params":{"input":"two","muted":false}
        })
    );
    assert!(substitute(&mut json!({"input":"missing"}), &resolved).is_err());
    assert!(substitute(&mut json!({"input":false}), &resolved).is_err());
}
