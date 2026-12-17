#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End-to-end: a realistic YAML config parses, validates and drives condition evaluation.

use std::collections::BTreeMap;

use serde_json::json;
use spil_model::asset::AssetRef;
use spil_model::button::{ActionStep, Icon};
use spil_model::condition::Truth;
use spil_model::config::{Config, ValidationKind};
use spil_protocol::state::{StatePath, StateValue};

const HASH: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn yaml() -> String {
    format!(
        r#"
buttons:
  mute:
    id: mute
    notes: Toggles the mic
    label: Mute
    icon: {{ glyph: mic-off }}
    press_policy: queue
    actions:
      - connector: obs
        action: toggle_mute
  airhorn:
    id: airhorn
    label:
      - "Horn "
      - state: ha.sensor.co2
    icon: {{ asset: "{HASH}" }}
    actions:
      - connector: soundboard
        action: play
        params:
          sound: {{ url: "http://homeassistant.local:8123/x.wav" }}
          route: both
      - delay_ms: 250
      - back
  scene:
    id: scene
    icon: {{ url: "https://example.com/a.png", sha256: "{HASH}" }}
    actions: [home, {{ navigate: second }}]
    variants:
      - when: {{ state: desk-pc.os, eq: windows }}
        actions:
          - connector: pc
            action: run
  logo:
    id: logo
    icon: {{ path: assets/logo.svg }}
  sugar:
    id: sugar
    icon: assets/sugar.png
  urlsugar:
    id: urlsugar
    icon: https://example.com/b.webp
pages:
  main:
    id: main
    grid: {{ cols: 5, rows: 3 }}
    placements:
      - {{ button: mute, at: {{ col: 0, row: 0 }} }}
      - {{ button: airhorn, at: {{ col: 1, row: 0 }} }}
      - {{ button: scene, at: {{ col: 4, row: 2 }} }}
  second:
    id: second
profiles:
  base:
    id: base
    home: main
    pages: [main, second]
  gaming:
    id: gaming
    extends: [base]
    home: main
    unavailable: hide
contexts:
  gaming:
    id: gaming
    profile: gaming
    priority: 10
    when:
      all:
        - {{ state: desk-pc.os, eq: windows }}
        - any:
            - {{ state: pc.focused_app, eq: cs2 }}
            - {{ state: obs.streaming, eq: true }}
machines:
  desks:
    id: desks
    members: [desk-pc]
app_aliases:
  cs2: ["Counter-Strike 2"]
"#
    )
}

fn state(entries: &[(&str, StateValue)]) -> BTreeMap<StatePath, StateValue> {
    entries
        .iter()
        .map(|(k, v)| (k.parse().unwrap(), v.clone()))
        .collect()
}

fn known(v: serde_json::Value) -> StateValue {
    StateValue::Known(v)
}

#[test]
fn spec_yaml_parses_and_validates() {
    let config: Config = serde_saphyr::from_str(&yaml()).unwrap();
    assert_eq!(config.validate(), Ok(()));

    let b = &config.buttons;
    assert!(matches!(
        b[&"mute".parse().unwrap()].icon,
        Some(Icon::Glyph(_))
    ));
    assert!(matches!(
        b[&"airhorn".parse().unwrap()].icon,
        Some(Icon::Asset(AssetRef::Hash { .. }))
    ));
    assert!(matches!(
        b[&"scene".parse().unwrap()].icon,
        Some(Icon::Asset(AssetRef::Url {
            sha256: Some(_),
            ..
        }))
    ));
    assert!(matches!(
        b[&"logo".parse().unwrap()].icon,
        Some(Icon::Asset(AssetRef::Path { .. }))
    ));
    assert!(matches!(
        b[&"sugar".parse().unwrap()].icon,
        Some(Icon::Asset(AssetRef::Path { .. }))
    ));
    assert!(matches!(
        b[&"urlsugar".parse().unwrap()].icon,
        Some(Icon::Asset(AssetRef::Url { sha256: None, .. }))
    ));

    let airhorn = &b[&"airhorn".parse().unwrap()];
    let ActionStep::Invoke(invoke) = &airhorn.actions[0] else {
        panic!("not an invoke")
    };
    assert_eq!(
        invoke.params["sound"],
        json!({"url": "http://homeassistant.local:8123/x.wav"})
    );
    assert_eq!(invoke.params["route"], json!("both"));
    assert_eq!(airhorn.actions[2], ActionStep::Back);
    assert_eq!(
        config.app_aliases.normalize("counter-strike 2"),
        Some("cs2")
    );
}

#[test]
fn config_round_trips_through_yaml_and_json() {
    let config: Config = serde_saphyr::from_str(&yaml()).unwrap();
    let json = serde_json::to_value(&config).unwrap();
    assert_eq!(serde_json::from_value::<Config>(json).unwrap(), config);
}

#[test]
fn spec_condition_evaluates_against_state() {
    let config: Config = serde_saphyr::from_str(&yaml()).unwrap();
    let when = &config.contexts[&"gaming".parse().unwrap()].when;
    let windows = known(json!("windows"));

    let cases = [
        (
            state(&[
                ("desk-pc.os", windows.clone()),
                ("pc.focused_app", known(json!("cs2"))),
            ]),
            Truth::True,
        ),
        (
            state(&[
                ("desk-pc.os", windows.clone()),
                ("obs.streaming", known(json!(true))),
            ]),
            Truth::True,
        ),
        (
            state(&[
                ("desk-pc.os", windows.clone()),
                ("pc.focused_app", known(json!("chrome"))),
                ("obs.streaming", known(json!(false))),
            ]),
            Truth::False,
        ),
        (
            state(&[
                ("desk-pc.os", known(json!("linux"))),
                ("pc.focused_app", known(json!("cs2"))),
            ]),
            Truth::False,
        ),
        (
            state(&[
                ("desk-pc.os", windows.clone()),
                ("pc.focused_app", StateValue::Unknown),
            ]),
            Truth::Unknown,
        ),
        (
            state(&[
                ("desk-pc.os", windows.clone()),
                ("pc.focused_app", StateValue::Unknown),
                ("obs.streaming", known(json!(true))),
            ]),
            Truth::True,
        ),
        (
            state(&[
                ("desk-pc.os", StateValue::Unknown),
                ("pc.focused_app", known(json!("chrome"))),
                ("obs.streaming", known(json!(false))),
            ]),
            Truth::False,
        ),
        (state(&[("desk-pc.os", windows)]), Truth::False),
        (state(&[]), Truth::False),
    ];
    for (i, (map, expected)) in cases.iter().enumerate() {
        assert_eq!(when.evaluate(map), *expected, "case {i}");
    }
    assert!(!Truth::Unknown.is_active());
}

#[test]
fn broken_config_reports_every_problem() {
    let broken = yaml()
        .replace("button: airhorn,", "button: airhorn2,")
        .replace("navigate: second", "navigate: missing")
        .replace("extends: [base]", "extends: [gaming]");
    let config: Config = serde_saphyr::from_str(&broken).unwrap();
    let errors = config.validate().unwrap_err();
    let rendered: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert!(
        rendered
            .contains(&"pages/main: placement 1 references unknown button \"airhorn2\"".to_owned()),
        "{rendered:#?}"
    );
    assert!(
        rendered
            .iter()
            .any(|e| e.starts_with("buttons/scene: action 1 navigate references unknown page")),
        "{rendered:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| matches!(e.kind, ValidationKind::ExtendsCycle(_))),
        "{rendered:#?}"
    );
}

#[test]
fn bad_asset_reference_in_yaml_is_a_parse_error() {
    let err = serde_saphyr::from_str::<Config>("buttons:\n  a:\n    id: a\n    icon: mic-off\n")
        .unwrap_err();
    assert!(
        err.to_string().contains("unrecognized asset reference"),
        "{err}"
    );
}
