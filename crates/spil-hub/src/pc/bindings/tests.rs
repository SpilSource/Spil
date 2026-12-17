use super::*;
use std::collections::BTreeMap;

fn snapshot() -> StateSnapshot {
    StateSnapshot {
        stream: "pc".into(),
        seq: 1,
        entries: BTreeMap::from([
            (
                "actions".into(),
                StateValue::Known(json!([
                    "volume.set",
                    "volume.app_mute",
                    "volume.mute",
                    "input.text"
                ])),
            ),
            ("focused_app".into(), StateValue::Known(json!("music"))),
            ("volume".into(), StateValue::Known(json!(0.98))),
            ("muted".into(), StateValue::Known(json!(true))),
        ]),
    }
}

#[test]
fn mixer_never_guesses_or_exceeds_device_range() {
    let mut state = snapshot();
    let bindings = PcBindings::default();
    assert_eq!(
        bindings.action(5, &state, "a".into()).unwrap().params,
        json!({"level":1.0})
    );
    assert_eq!(
        bindings.action(6, &state, "b".into()).unwrap().params,
        json!({"muted":false})
    );
    let focus = bindings.action(7, &state, "c".into());
    assert!(focus.is_some());
    let focus = focus.unwrap();
    assert_eq!(focus.action, "volume.app_mute");
    assert_eq!(focus.params, json!({"app":"music","muted":true}));
    state.entries.insert("muted".into(), StateValue::Unknown);
    state
        .entries
        .insert("focused_app".into(), StateValue::Known(Value::Null));
    state.entries.remove("volume");
    for index in 4..=7 {
        assert!(bindings.action(index, &state, "d".into()).is_none());
    }
}

#[test]
fn local_parameters_only_reach_capable_agent() {
    let bindings = PcBindings::parse(br#"[{"label":"Template","action":"input.text","params":{"text":"confidential"}},null,null,null]"#).unwrap();
    let mut state = snapshot();
    let render = bindings.render(8, &state, Activity::Idle);
    assert!(!format!("{bindings:?} {render:?}").contains("confidential"));
    let action = bindings.action(8, &state, "a".into()).unwrap();
    assert_eq!(action.params, json!({"text":"confidential"}));
    state.entries.remove("actions");
    assert!(bindings.action(8, &state, "b".into()).is_none());
    assert!(
        PcBindings::parse(
            br#"[{"label":"X","action":"agent.approve","params":{}},null,null,null]"#
        )
        .is_err()
    );
}
