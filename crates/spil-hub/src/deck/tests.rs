use super::*;
use serde_json::json;
use spil_protocol::RichButton;
use spil_protocol::render::Tone;

const KEYS: [(&str, &str); 12] = [
    ("Microphone", "mic"),
    ("Camera", "camera"),
    ("Share screen", "monitor"),
    ("Record", "record"),
    ("Studio lights", "sun"),
    ("Desk lamp", "lamp"),
    ("Focus", "moon"),
    ("Music", "music"),
    ("Live", "radio"),
    ("Chat", "chat"),
    ("Headphones", "headphones"),
    ("Be right back", "coffee"),
];

#[test]
fn initial_snapshot_has_only_camera_studio_lights_and_music_on() {
    let state = Deck::new().unwrap().initial();
    assert_eq!(state.stream.as_str(), "mock");
    assert_eq!(state.seq, 0);
    assert_eq!(state.entries.len(), KEYS.len());
    for (_, key) in KEYS {
        let on = matches!(key, "camera" | "sun" | "music");
        assert_eq!(
            state.entries.get(key),
            Some(&StateValue::Known(json!(on))),
            "{key}"
        );
    }
}

#[test]
fn each_index_routes_its_own_toggle_and_preserves_invocation_id() {
    let deck = Deck::new().unwrap();
    for (index, (_, key)) in KEYS.into_iter().enumerate() {
        let id = InvocationId::new(format!("press-{index}"));
        assert_eq!(
            deck.action(index, id.clone()),
            Some(ActionInvoke {
                invocation: id,
                action: "toggle".into(),
                params: json!({"key": key}),
            })
        );
    }
    assert_eq!(deck.action(KEYS.len(), "extra".into()), None);
}

#[test]
fn toggle_returns_just_the_changed_entry_from_the_supplied_snapshot() {
    let deck = Deck::new().unwrap();
    let mut state = deck.initial();
    state.seq = 42;
    for (_, key) in KEYS {
        for on in [true, false] {
            state
                .entries
                .insert(key.into(), StateValue::Known(json!(on)));
            let action = ActionInvoke {
                invocation: format!("{key}-{on}").into(),
                action: "toggle".into(),
                params: json!({"key": key}),
            };
            assert_eq!(
                deck.invoke(&action, &state).unwrap(),
                BTreeMap::from([(key.into(), StateValue::Known(json!(!on)))])
            );
        }
    }
}

#[test]
fn rich_controls_follow_their_own_state_and_show_activity() {
    let deck = Deck::new().unwrap();
    let mut state = deck.initial();
    for (index, (label, key)) in KEYS.into_iter().enumerate() {
        for (on, activity) in [(false, Activity::Pending), (true, Activity::Done)] {
            state
                .entries
                .insert(key.into(), StateValue::Known(json!(on)));
            let tone = match (on, key) {
                (false, _) => Tone::Neutral,
                (_, "mic" | "camera" | "chat") => Tone::Positive,
                (_, "record" | "radio") => Tone::Danger,
                (_, "sun" | "lamp" | "coffee") => Tone::Warning,
                _ => Tone::Accent,
            };
            assert_eq!(
                deck.render(index, &state, activity),
                ControlContent::Rich(RichButton {
                    label: label.into(),
                    icon: Some(key.into()),
                    tone,
                    active: on,
                    available: true,
                    activity,
                })
            );
        }
    }
    assert_eq!(
        deck.render(KEYS.len(), &state, Activity::Idle),
        ControlContent::Clear
    );
}

#[test]
fn unavailable_state_disables_the_button_and_rejects_the_toggle() {
    let deck = Deck::new().unwrap();
    let action = ActionInvoke {
        invocation: "press".into(),
        action: "toggle".into(),
        params: json!({"key": "camera"}),
    };
    for value in [
        Some(StateValue::Unknown),
        None,
        Some(StateValue::Known(json!("true"))),
    ] {
        let mut state = deck.initial();
        state.entries.remove("camera");
        if let Some(value) = value {
            state.entries.insert("camera".into(), value);
        }
        assert!(deck.invoke(&action, &state).is_err());
        assert_eq!(
            deck.render(1, &state, Activity::Failed),
            ControlContent::Rich(RichButton {
                label: "Camera".into(),
                icon: Some("camera".into()),
                tone: Tone::Neutral,
                active: false,
                available: false,
                activity: Activity::Failed,
            })
        );
    }
}

#[test]
fn a_different_stream_cannot_supply_a_mock_key() {
    let deck = Deck::new().unwrap();
    let mut state = deck.initial();
    state.stream = "other".into();
    assert!(matches!(
        deck.render(1, &state, Activity::Idle),
        ControlContent::Rich(RichButton {
            active: false,
            available: false,
            ..
        })
    ));
    assert!(
        deck.invoke(&deck.action(1, "press".into()).unwrap(), &state)
            .is_err()
    );
}

#[test]
fn connector_rejects_unknown_actions_bad_params_and_undeclared_keys() {
    let deck = Deck::new().unwrap();
    let mut state = deck.initial();
    state
        .entries
        .insert("extra".into(), StateValue::Known(json!(true)));
    for (action, params) in [
        ("reset", json!({"key": "mic"})),
        ("toggle", json!({})),
        ("toggle", json!({"key": 0})),
        ("toggle", json!({"key": "extra"})),
    ] {
        let request = ActionInvoke {
            invocation: "bad".into(),
            action: action.into(),
            params,
        };
        assert!(deck.invoke(&request, &state).is_err(), "{request:?}");
    }
}
