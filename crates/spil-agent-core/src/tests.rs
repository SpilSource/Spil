use std::sync::Arc;

use serde_json::{Value, json};
use spil_platform::fakes::{FakePlatform, InputEvent, MediaAction};
use spil_platform::{
    Key, KeyChord, MenuCallback, Modifier, PlatformError, Shell, Tray, TrayMenuItem, Volume,
    WindowInfo,
};
use spil_protocol::SideEffect;
use tempfile::tempdir;

use super::*;

fn request(id: &str, action: &str, params: Value) -> ActionInvoke {
    ActionInvoke {
        invocation: id.into(),
        action: action.into(),
        params,
    }
}

fn menu_id(fake: &FakePlatform, prefix: &str) -> String {
    let item = fake
        .tray
        .menu()
        .into_iter()
        .find(|i| i.id.starts_with(prefix));
    assert!(item.is_some(), "missing {prefix}: {:?}", fake.tray.menu());
    item.unwrap().id
}

#[test]
fn unsupported_platform_has_unknown_readings_and_no_actions() {
    let dir = tempdir().unwrap();
    let agent = Agent::new(
        Platform::unsupported(),
        "macos",
        dir.path().into(),
        true,
        true,
    )
    .unwrap();
    assert!(agent.capabilities().actions.is_empty());
    assert_eq!(
        agent.entries(),
        BTreeMap::from([
            ("os".into(), StateValue::Known(json!("macos"))),
            ("focused_app".into(), StateValue::Unknown),
            ("muted".into(), StateValue::Unknown),
            ("volume".into(), StateValue::Unknown),
            ("audio_monitor".into(), StateValue::Unknown),
            ("audio_mic".into(), StateValue::Unknown),
            ("cache_bytes".into(), StateValue::Known(json!(0))),
        ])
    );
}

#[test]
fn opt_in_is_per_capability_and_requires_a_tray() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    for (shell, input) in [(false, false), (true, false), (false, true), (true, true)] {
        let agent = Agent::new(fake.platform(), "linux", dir.path().into(), shell, input).unwrap();
        let caps = agent.capabilities();
        let effect = |name| {
            caps.actions
                .iter()
                .find(|a| a.id == name)
                .map(|a| a.side_effect)
        };
        assert_eq!(effect("shell.run"), shell.then_some(SideEffect::Shell));
        assert_eq!(effect("input.text"), input.then_some(SideEffect::Input));
        assert_eq!(effect("input.chord"), input.then_some(SideEffect::Input));
        assert_eq!(effect("media.next"), Some(SideEffect::Local));
        assert_eq!(effect("volume.app_set"), Some(SideEffect::Local));
        assert_eq!(effect("audio.play"), Some(SideEffect::Local));
        assert_eq!(caps.state.len(), 7);
        for action in &caps.actions {
            assert_eq!(action.params_schema["type"], "object");
            assert_eq!(action.params_schema["additionalProperties"], false);
        }
        let set = caps.actions.iter().find(|a| a.id == "volume.set").unwrap();
        assert_eq!(
            set.params_schema["properties"]["level"]["maximum"].as_f64(),
            Some(1.0)
        );
        if !input {
            assert!(
                agent
                    .execute(&request("off", "input.text", json!({"text":"x"})))
                    .is_err()
            );
            assert!(fake.notify.sent().is_empty());
        }
    }
    let headless = Platform::unsupported().with_input(Arc::new(fake.input.clone()));
    assert!(
        Agent::new(headless, "linux", dir.path().into(), true, true)
            .unwrap()
            .capabilities()
            .actions
            .is_empty()
    );
    let master_only = Platform::unsupported().with_volume(Arc::new(spil_platform::Unsupported));
    let agent = Agent::new(master_only, "linux", dir.path().into(), false, false).unwrap();
    assert!(
        !agent
            .capabilities()
            .actions
            .iter()
            .any(|a| a.id.starts_with("volume.app_"))
    );
}

#[test]
fn audio_only_accepts_a_resolved_hash_and_exact_route_options() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), true, true).unwrap();
    let hash = spil_protocol::AssetHash::from_digest([1; 32]);
    let sound = json!({"asset":hash});
    for (n, params) in [
        json!({}),
        json!({"sound":hash}),
        json!({"sound":[hash]}),
        json!({"sound":{"asset":"sha256:ABC"}}),
        json!({"sound":{"url":"https://example.org/a.wav"}}),
        json!({"sound":{"path":"assets/a.wav"}}),
        json!({"sound":{"asset":hash,"path":"assets/a.wav"}}),
        json!({"sound":sound,"url":"https://example.org/a.wav"}),
        json!({"sound":sound,"route":"default"}),
        json!({"sound":sound,"route":null}),
        json!({"sound":sound,"route":{"mic":null}}),
        json!({"sound":sound,"monitor":1.000000001,"route":"mic"}),
        json!({"sound":sound,"mic":-0.1,"route":"monitor"}),
        json!({"sound":sound,"duck":1}),
    ]
    .into_iter()
    .enumerate()
    {
        let action = request(&n.to_string(), "audio.play", params);
        assert!(
            matches!(agent.execute(&action), Err(AgentError::Invalid)),
            "{n}"
        );
    }
    assert!(fake.notify.sent().is_empty());
}

#[test]
fn playback_binds_verified_content_and_routes_to_the_invocation() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    let mut cache = SoundCache::open(dir.path(), 100).unwrap();
    let hash = AssetHash::from_digest(Sha256::digest(b"bell").into());
    let other = AssetHash::from_digest(Sha256::digest(b"other").into());
    let sound = json!({"asset":hash});
    let state = agent.entries_with_cache(9);
    assert_eq!(state["audio_monitor"], StateValue::Known(json!(true)));
    assert_eq!(state["audio_mic"], StateValue::Known(json!(true)));
    assert_eq!(state["cache_bytes"], StateValue::Known(json!(9)));
    let action = request("wrong", "audio.play", json!({"sound":sound}));
    let prepared = agent.prepare_action(action.clone()).unwrap();
    assert_eq!(prepared.asset(), Some(hash));
    let wrong = cache.insert(other, b"other".to_vec()).unwrap();
    assert!(matches!(
        prepared.execute(Some(wrong)),
        Err(AgentError::Sound)
    ));
    assert!(matches!(
        agent.prepare_action(action),
        Err(AgentError::Duplicate)
    ));
    assert!(fake.audio_out.routed().is_empty());
    for (n, (params, expected)) in [
        (json!({"sound":sound}), (1.0, 1.0, false)),
        (
            json!({"sound":sound,"route":"both","monitor":0.2,"mic":0.5,"duck":true}),
            (0.2, 0.5, true),
        ),
        (
            json!({"sound":sound,"route":"monitor","monitor":0.25}),
            (0.25, 0.0, false),
        ),
        (
            json!({"sound":sound,"route":"mic","mic":0.75}),
            (0.0, 0.75, false),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let prepared = agent
            .prepare_action(request(&n.to_string(), "audio.play", params))
            .unwrap();
        let verified = cache.insert(hash, b"bell".to_vec()).unwrap();
        assert!(prepared.execute(Some(verified)).is_ok());
        let routed = &fake.audio_out.routed()[n];
        assert_eq!(routed.bytes, b"bell");
        assert_eq!((routed.monitor, routed.mic, routed.duck), expected);
    }
}

#[test]
fn local_actions_dispatch_once_across_clones_and_report_live_state() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    assert_eq!(
        agent.entries().get("focused_app"),
        Some(&StateValue::Unknown)
    );
    fake.focused_window.focus(Some(WindowInfo {
        process_name: "firefox".into(),
        title: "private".into(),
    }));
    for name in [
        "media.play_pause",
        "media.stop",
        "media.next",
        "media.previous",
    ] {
        let action = request(name, name, json!({}));
        agent.execute(&action).unwrap();
        assert!(agent.clone().execute(&action).is_err());
    }
    assert_eq!(
        fake.media.actions(),
        [
            MediaAction::PlayPause,
            MediaAction::Stop,
            MediaAction::Next,
            MediaAction::Previous
        ]
    );
    agent
        .execute(&request("5", "volume.set", json!({"level":0.25})))
        .unwrap();
    agent
        .execute(&request("6", "volume.mute", json!({"muted":true})))
        .unwrap();
    let state = agent.entries();
    assert_eq!(state["focused_app"], StateValue::Known(json!("firefox")));
    assert_eq!(state["volume"], StateValue::Known(json!(0.25)));
    assert_eq!(state["muted"], StateValue::Known(json!(true)));
    assert!(
        agent
            .execute(&request("5", "volume.mute", json!({"muted":false})))
            .is_err()
    );
}

#[test]
fn malformed_params_never_reach_platform_or_review() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), true, true).unwrap();
    for (n, (name, params)) in [
        ("media.next", json!([])),
        ("media.stop", json!({"x":0})),
        ("volume.set", json!({"level":1.000000001})),
        ("volume.set", json!({"level":-0.01})),
        ("volume.mute", json!({"muted":1})),
        ("shell.run", json!({"command":"echo secret","extra":false})),
        ("shell.run", json!({"command":"safe\nsecret"})),
        ("shell.run", json!({"command":"x".repeat(1024)})),
        ("input.text", json!({"text":"\u{202e}secret"})),
        (
            "input.chord",
            json!({"chord":{"modifiers":[],"key":{"named":{"function":25}}}}),
        ),
        (
            "input.chord",
            json!({"chord":{"modifiers":[],"key":{"char":"a"},"unexpected":1}}),
        ),
        (
            "input.chord",
            json!({"chord":{"modifiers":["ctrl","ctrl"],"key":{"char":"a"}}}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let error = agent
            .execute(&request(&n.to_string(), name, params))
            .unwrap_err();
        assert!(!format!("{error:?} {error}").contains("secret"));
    }
    assert!(fake.media.actions().is_empty());
    assert!(fake.notify.sent().is_empty());
    assert_eq!(
        agent.entries().get("volume"),
        Some(&StateValue::Known(json!(0.5)))
    );
}

#[test]
fn review_is_local_exact_persistent_and_revocable() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let start =
        |input| Agent::new(fake.platform(), "linux", dir.path().into(), false, input).unwrap();
    let agent = start(true);
    let text = |id, value: &str| request(id, "input.text", json!({"text":value}));
    let first = text("1", "secret value");
    let error = agent.execute(&first).unwrap_err();
    assert!(!format!("{error:?} {error}").contains("secret"));
    let approve = menu_id(&fake, "approve");
    assert!(
        fake.tray
            .menu()
            .iter()
            .any(|i| i.label.contains("secret value"))
    );
    assert_eq!(fake.notify.sent().len(), 1);
    assert!(agent.execute(&text("2", "secret value!")).is_err());
    assert!(fake.tray.select(&approve));
    assert!(agent.execute(&first).is_err());
    assert!(fake.input.events().is_empty());
    agent.execute(&text("3", "secret value")).unwrap();
    assert!(agent.execute(&text("4", "secret value!")).is_err());
    assert!(!fake.tray.select(&approve));
    assert!(fake.tray.select(&menu_id(&fake, "deny")));
    drop(agent);
    let stored = std::fs::read_to_string(dir.path().join("approvals.json")).unwrap();
    assert!(!stored.contains("secret"));
    assert!(
        stored
            .split('"')
            .any(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    );
    assert!(start(false).execute(&text("5", "secret value")).is_err());
    let restarted = start(true);
    restarted.execute(&text("6", "secret value")).unwrap();
    assert!(fake.tray.select(&menu_id(&fake, "revoke")));
    assert!(restarted.execute(&text("7", "secret value")).is_err());
    drop(restarted);
    assert!(start(true).execute(&text("8", "secret value")).is_err());
    assert_eq!(
        fake.input.events(),
        [
            InputEvent::Text("secret value".into()),
            InputEvent::Text("secret value".into())
        ]
    );
}

#[test]
fn chord_review_covers_modifiers_and_key() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, true).unwrap();
    let chord = KeyChord::new(Key::Char('v')).with_modifier(Modifier::Ctrl);
    let press = |id, chord: &KeyChord| request(id, "input.chord", json!({"chord":chord}));
    assert!(agent.execute(&press("1", &chord)).is_err());
    assert!(
        fake.tray
            .menu()
            .iter()
            .any(|i| i.label.contains("ctrl") && i.label.contains('v'))
    );
    assert!(fake.tray.select(&menu_id(&fake, "approve")));
    agent.execute(&press("2", &chord)).unwrap();
    assert!(
        agent
            .execute(&press("3", &chord.clone().with_modifier(Modifier::Shift)))
            .is_err()
    );
    assert_eq!(fake.input.events(), [InputEvent::Chord(chord)]);
}

#[test]
fn tray_status_and_quit_share_agent_lifetime() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    agent.set_status(TrayStatus::Connected);
    assert_eq!(fake.tray.status(), Some(TrayStatus::Connected));
    assert!(!agent.shutdown_requested());
    assert!(fake.tray.select("quit"));
    assert!(agent.clone().shutdown_requested());
    assert!(
        agent
            .execute(&request("1", "media.next", json!({})))
            .is_err()
    );
}

#[derive(Default)]
struct AppVolume(std::sync::Mutex<Vec<(String, Value)>>);

impl Volume for AppVolume {
    fn volume(&self) -> Result<f32, PlatformError> {
        Ok(f32::NAN)
    }
    fn is_muted(&self) -> Result<bool, PlatformError> {
        Ok(false)
    }
    fn set_volume(&self, _: f32) -> Result<(), PlatformError> {
        Ok(())
    }
    fn set_muted(&self, _: bool) -> Result<(), PlatformError> {
        Ok(())
    }
    fn supports_app_volume(&self) -> bool {
        true
    }
    fn set_app_volume(&self, app: &str, level: f32) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push((app.to_owned(), json!(level)));
        Ok(())
    }
    fn set_app_muted(&self, app: &str, muted: bool) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push((app.to_owned(), json!(muted)));
        Ok(())
    }
}

#[test]
fn app_support_is_independent_of_master_and_invalid_samples_are_unknown() {
    let dir = tempdir().unwrap();
    let volume = Arc::new(AppVolume::default());
    let agent = Agent::new(
        Platform::unsupported().with_volume(volume.clone()),
        "linux",
        dir.path().into(),
        false,
        false,
    )
    .unwrap();
    assert_eq!(agent.capabilities().actions.len(), 4);
    assert_eq!(agent.entries()["volume"], StateValue::Unknown);
    assert_eq!(agent.entries()["muted"], StateValue::Known(json!(false)));
    for (n, app) in ["", " ", "a\0b", "x\n", &"x".repeat(1024)]
        .iter()
        .enumerate()
    {
        assert!(
            agent
                .execute(&request(
                    &n.to_string(),
                    "volume.app_set",
                    json!({"app":app, "level":1})
                ))
                .is_err()
        );
    }
    agent
        .execute(&request(
            "set",
            "volume.app_set",
            json!({"app":"Firefox","level":0.5}),
        ))
        .unwrap();
    agent
        .execute(&request(
            "mute",
            "volume.app_mute",
            json!({"app":"Music","muted":true}),
        ))
        .unwrap();
    assert_eq!(
        *volume.0.lock().unwrap(),
        [
            ("Firefox".into(), json!(0.5)),
            ("Music".into(), json!(true))
        ]
    );
}

struct TestShell;

impl Shell for TestShell {
    fn command(&self, script: &str) -> Result<std::process::Command, PlatformError> {
        #[cfg(unix)]
        let mut command = std::process::Command::new("sh");
        #[cfg(unix)]
        command.args([
            "-c",
            if script == "check token" {
                "test -z \"${SPIL_AGENT_TOKEN+x}\""
            } else {
                "exit 1"
            },
        ]);
        #[cfg(windows)]
        let mut command = std::process::Command::new("cmd.exe");
        #[cfg(windows)]
        command.args([
            "/d",
            "/c",
            if script == "check token" {
                "if defined SPIL_AGENT_TOKEN exit /b 1"
            } else {
                "exit /b 1"
            },
        ]);
        command.env("SPIL_AGENT_TOKEN", "private token");
        Ok(command)
    }
}

#[test]
fn shell_requires_approval_removes_token_and_checks_exit() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(
        fake.platform().with_shell(Arc::new(TestShell)),
        "linux",
        dir.path().into(),
        true,
        false,
    )
    .unwrap();
    let shell = |id, command: &str| request(id, "shell.run", json!({"command":command}));
    assert!(agent.execute(&shell("1", "check token")).is_err());
    assert!(fake.tray.select(&menu_id(&fake, "approve")));
    agent.execute(&shell("2", "check token")).unwrap();
    assert!(agent.execute(&shell("3", "check token!")).is_err());
    assert!(fake.tray.select(&menu_id(&fake, "approve")));
    let error = agent.execute(&shell("4", "check token!")).unwrap_err();
    assert!(!format!("{error} {error:?}").contains("token"));
}

#[derive(Default)]
struct CapturingTray(std::sync::Mutex<Vec<(Vec<TrayMenuItem>, MenuCallback)>>);

impl Tray for CapturingTray {
    fn set_status(&self, _: TrayStatus) -> Result<(), PlatformError> {
        Ok(())
    }
    fn set_menu(
        &self,
        items: Vec<TrayMenuItem>,
        callback: MenuCallback,
    ) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push((items, callback));
        Ok(())
    }
}

#[test]
fn old_menu_callback_cannot_approve_new_review_or_resurrect_denial() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let tray = Arc::new(CapturingTray::default());
    let agent = Agent::new(
        fake.platform().with_tray(tray.clone()),
        "linux",
        dir.path().into(),
        true,
        true,
    )
    .unwrap();
    let text = |id, value: &str| request(id, "input.text", json!({"text":value}));
    assert!(agent.execute(&text("1", "first")).is_err());
    let current = || {
        let menu = tray.0.lock().unwrap();
        assert!(menu.len() >= 2);
        menu.last().unwrap().clone()
    };
    let item = |items: &[TrayMenuItem], prefix: &str| {
        items
            .iter()
            .find(|i| i.id.starts_with(prefix))
            .unwrap()
            .id
            .clone()
    };
    let (old, stale) = current();
    stale(&item(&old, "deny"));
    assert!(agent.execute(&text("2", "changed")).is_err());
    let (new, callback) = current();
    stale(&item(&old, "approve"));
    stale(&item(&new, "approve"));
    callback(&item(&old, "approve"));
    assert!(agent.execute(&text("3", "first")).is_err());
    assert!(agent.execute(&text("4", "changed")).is_err());
    assert!(fake.input.events().is_empty());
}

#[test]
fn corrupt_approval_store_fails_closed() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    std::fs::write(dir.path().join("approvals.json"), r#"["not-a-digest"]"#).unwrap();
    assert!(Agent::new(fake.platform(), "linux", dir.path().into(), true, true).is_err());
}

#[test]
fn oversized_focus_cannot_break_the_hub_session() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    fake.focused_window.focus(Some(WindowInfo {
        process_name: "é".repeat(513),
        title: String::new(),
    }));
    assert!(matches!(
        agent.entries()["focused_app"],
        StateValue::Unknown
    ));
}

#[test]
fn malformed_chord_wire_shapes_never_reach_review() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, true).unwrap();
    for (n, key) in [
        json!({"named":{"enter":null}}),
        json!({"char":"\t"}),
        json!({"char":"🚀"}),
    ]
    .into_iter()
    .enumerate()
    {
        let action = request(
            &n.to_string(),
            "input.chord",
            json!({"chord":{"modifiers":[],"key":key}}),
        );
        assert!(matches!(agent.execute(&action), Err(AgentError::Invalid)));
    }
    assert!(fake.notify.sent().is_empty());
}

#[test]
fn review_survives_quotes_and_escapes_without_truncating_the_end() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), true, true).unwrap();
    let command = format!("{} & \"x\" ", "\\".repeat(41));
    assert_eq!(command.len(), 48);
    for (id, value) in [("1", command.clone()), ("2", "changed".to_owned())] {
        assert!(
            agent
                .execute(&request(id, "shell.run", json!({"command":value})))
                .is_err()
        );
    }
    let review = format!("shell.run: {}", json!(command));
    let menu = fake.tray.menu();
    let approved = menu
        .iter()
        .find(|item| item.id.starts_with("approve"))
        .unwrap();
    assert!(approved.label.ends_with(&review));
    assert_eq!(fake.notify.sent()[0].body, review);
    assert!(fake.shell.scripts().is_empty());
}

#[test]
fn racing_sessions_can_only_dispatch_once() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    let action = request("same", "media.next", json!({}));
    std::thread::scope(|s| {
        let runs = (0..8)
            .map(|_| s.spawn(|| agent.execute(&action)))
            .collect::<Vec<_>>();
        let successes = runs
            .into_iter()
            .map(|t| t.join().unwrap())
            .filter(Result::is_ok)
            .count();
        assert_eq!(successes, 1);
    });
    assert_eq!(fake.media.actions(), [MediaAction::Next]);
    drop(agent);
    let another_session =
        Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    assert!(matches!(
        another_session.execute(&action),
        Err(AgentError::Duplicate)
    ));
    assert_eq!(fake.media.actions(), [MediaAction::Next]);
}

#[test]
fn failed_local_save_does_not_grant_approval() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, true).unwrap();
    let text = |id| request(id, "input.text", json!({"text":"test"}));
    assert!(agent.execute(&text("1")).is_err());
    std::fs::create_dir(dir.path().join("approvals.json")).unwrap();
    assert!(fake.tray.select(&menu_id(&fake, "approve")));
    assert!(agent.execute(&text("2")).is_err());
    assert!(fake.input.events().is_empty());
}

#[test]
fn approval_cannot_release_an_already_in_flight_press() {
    let dir = tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, true).unwrap();
    let text = |id| request(id, "input.text", json!({"text":"test"}));
    assert!(agent.execute(&text("1")).is_err());
    let buffered = agent.prepare(text("2"));
    assert!(fake.tray.select(&menu_id(&fake, "approve")));
    assert!(matches!(buffered(), Err(AgentError::ApprovalRequired)));
    assert!(fake.input.events().is_empty());
    assert!(agent.prepare(text("3"))().is_ok());
}
