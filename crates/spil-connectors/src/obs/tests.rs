mod fake;

use super::actions;
use fake::{Harness, within};
use serde_json::json;
use spil_protocol::{ActionPhase, SideEffect, StateValue};

#[test]
fn catalog_is_scoped_and_declares_streaming_as_network_access() {
    let catalog = actions();
    assert!(
        catalog
            .iter()
            .all(|a| a.id.starts_with("obs.") && a.params_schema["additionalProperties"] == false)
    );
    for action in ["obs.stream.start", "obs.stream.toggle", "obs.stream.stop"] {
        assert!(
            catalog
                .iter()
                .any(|a| a.id == action && a.side_effect == SideEffect::Network),
            "{action}"
        );
    }
}

#[tokio::test]
async fn authenticated_snapshot_events_and_scenes() {
    let mut h = Harness::new(Some("test password")).await;
    let mut obs = h.accept().await;
    let offline = h.invoke("obs.stream.start", json!({})).await;
    assert!(matches!(
        within(offline).await.unwrap(),
        ActionPhase::Failed { .. }
    ));
    obs.hello(true).await;
    obs.snapshot(true).await;
    let state = h.snapshot().await;
    assert_eq!(state["obs.scene"], StateValue::Known(json!("Intro")));
    assert_eq!(
        state["obs.scenes"],
        StateValue::Known(json!(r#"["Intro","Camera"]"#))
    );
    assert_eq!(state["obs.streaming"], StateValue::Known(json!(false)));
    assert_eq!(state["obs.recording"], StateValue::Known(json!(true)));
    assert_eq!(state["obs.muted"], StateValue::Known(json!(true)));
    assert_eq!(state.len(), super::keys().len());

    let reply = h
        .invoke("obs.scene.switch", json!({"scene":"Camera"}))
        .await;
    let req = obs
        .request("SetCurrentProgramScene", json!({"sceneName":"Camera"}))
        .await;
    obs.event(
        "CurrentProgramSceneChanged",
        4,
        json!({"sceneName":"Camera"}),
    )
    .await;
    assert_eq!(
        h.changed().await.unwrap()["obs.scene"],
        StateValue::Known(json!("Camera"))
    );
    obs.reply(&req, 100, json!({})).await;
    assert_eq!(within(reply).await.unwrap(), ActionPhase::Done);

    obs.event(
        "SceneListChanged",
        4,
        json!({"scenes":[{"sceneName":"Camera"}]}),
    )
    .await;
    assert_eq!(
        h.changed().await.unwrap()["obs.scenes"],
        StateValue::Known(json!(r#"["Camera"]"#))
    );
    obs.event("StreamStateChanged", 64, json!({"outputActive":true}))
        .await;
    assert_eq!(
        h.changed().await.unwrap()["obs.streaming"],
        StateValue::Known(json!(true))
    );
    obs.event("RecordStateChanged", 64, json!({"outputActive":false}))
        .await;
    assert_eq!(
        h.changed().await.unwrap()["obs.recording"],
        StateValue::Known(json!(false))
    );
    obs.event(
        "InputMuteStateChanged",
        8,
        json!({"inputName":"Music","inputMuted":false}),
    )
    .await;
    obs.event(
        "InputMuteStateChanged",
        8,
        json!({"inputName":"Studio mic","inputMuted":false}),
    )
    .await;
    assert_eq!(
        h.changed().await.unwrap()["obs.muted"],
        StateValue::Known(json!(false))
    );
    h.stop().await;
}

#[tokio::test]
async fn named_sources_mute_and_outputs() {
    let mut h = Harness::new(None).await;
    let mut obs = h.accept().await;
    obs.hello(false).await;
    obs.snapshot(false).await;
    assert_eq!(h.snapshot().await["obs.muted"], StateValue::Unknown);
    let reply = h
        .invoke(
            "obs.source.visibility",
            json!({"scene":"Intro","source":"Logo","visible":true}),
        )
        .await;
    obs.exchange(
        "GetSceneItemId",
        json!({"sceneName":"Intro","sourceName":"Logo"}),
        json!({"sceneItemId":42}),
    )
    .await;
    obs.exchange(
        "SetSceneItemEnabled",
        json!({"sceneName":"Intro","sceneItemId":42,"sceneItemEnabled":true}),
        json!({}),
    )
    .await;
    assert_eq!(within(reply).await.unwrap(), ActionPhase::Done);
    let reply = h
        .invoke("obs.mute.set", json!({"input":"Music","muted":true}))
        .await;
    obs.exchange(
        "SetInputMute",
        json!({"inputName":"Music","inputMuted":true}),
        json!({}),
    )
    .await;
    assert_eq!(within(reply).await.unwrap(), ActionPhase::Done);
    let reply = h.invoke("obs.mute.toggle", json!({"input":"Music"})).await;
    obs.exchange(
        "ToggleInputMute",
        json!({"inputName":"Music"}),
        json!({"inputMuted":false}),
    )
    .await;
    assert_eq!(within(reply).await.unwrap(), ActionPhase::Done);
    for (action, method) in [
        ("obs.stream.start", "StartStream"),
        ("obs.stream.stop", "StopStream"),
        ("obs.stream.toggle", "ToggleStream"),
        ("obs.record.start", "StartRecord"),
        ("obs.record.stop", "StopRecord"),
        ("obs.record.toggle", "ToggleRecord"),
        ("obs.replay.start", "StartReplayBuffer"),
        ("obs.replay.stop", "StopReplayBuffer"),
        ("obs.replay.toggle", "ToggleReplayBuffer"),
        ("obs.replay.save", "SaveReplayBuffer"),
        ("obs.virtual_camera.start", "StartVirtualCam"),
        ("obs.virtual_camera.stop", "StopVirtualCam"),
        ("obs.virtual_camera.toggle", "ToggleVirtualCam"),
    ] {
        let reply = h.invoke(action, json!({})).await;
        obs.exchange(method, json!({}), json!({})).await;
        assert_eq!(within(reply).await.unwrap(), ActionPhase::Done, "{action}");
    }
    h.stop().await;
}

#[tokio::test]
async fn bad_params_and_obs_errors_fail_only_that_invocation() {
    let mut h = Harness::new(None).await;
    let mut obs = h.accept().await;
    obs.hello(false).await;
    obs.snapshot(false).await;
    h.snapshot().await;
    for (action, params) in [
        ("obs.scene.switch", json!({"scene":""})),
        ("obs.mute.set", json!({"input":"Mic","muted":"yes"})),
        ("obs.stream.toggle", json!({"unexpected":1})),
        ("obs.stream.start", json!([])),
        ("obs.StartStream", json!({})),
    ] {
        let reply = h.invoke(action, params).await;
        assert!(matches!(
            within(reply).await.unwrap(),
            ActionPhase::Failed { .. }
        ));
    }
    let reply = h.invoke("obs.replay.save", json!({})).await;
    let req = obs.request("SaveReplayBuffer", json!({})).await;
    obs.reply(&req, 504, json!({})).await;
    let ActionPhase::Failed { reason } = within(reply).await.unwrap() else {
        panic!("expected rejection")
    };
    assert!(reason.contains("504"));
    assert!(!reason.contains("private"));
    let reply = h.invoke("obs.record.start", json!({})).await;
    obs.exchange("StartRecord", json!({}), json!({})).await;
    assert_eq!(within(reply).await.unwrap(), ActionPhase::Done);
    h.stop().await;
}

#[tokio::test]
async fn mismatched_response_disconnects_and_reconnect_never_replays() {
    let mut h = Harness::new(None).await;
    let mut obs = h.accept().await;
    obs.hello(false).await;
    obs.snapshot(true).await;
    h.snapshot().await;
    let reply = h.invoke("obs.stream.start", json!({})).await;
    let mut req = obs.request("StartStream", json!({})).await;
    req["requestId"] = json!("wrong");
    obs.reply(&req, 100, json!({})).await;
    assert!(matches!(
        within(reply).await.unwrap(),
        ActionPhase::Failed { .. }
    ));
    assert!(h.changed().await.is_none());
    let reply = h.invoke("obs.record.toggle", json!({})).await;
    assert!(matches!(
        within(reply).await.unwrap(),
        ActionPhase::Failed { .. }
    ));
    let mut obs = h.accept().await;
    obs.hello(false).await;
    obs.snapshot(false).await;
    assert_eq!(h.snapshot().await["obs.muted"], StateValue::Unknown);
    let reply = h.invoke("obs.virtual_camera.stop", json!({})).await;
    obs.request("StopVirtualCam", json!({})).await;
    let pending = h.invoke("obs.stream.toggle", json!({})).await;
    drop(obs);
    assert!(matches!(
        within(reply).await.unwrap(),
        ActionPhase::Failed { .. }
    ));
    assert!(matches!(
        within(pending).await.unwrap(),
        ActionPhase::Failed { .. }
    ));
    assert!(h.changed().await.is_none());
    h.stop().await;
}

#[tokio::test]
async fn closing_requests_cancels_stalled_handshake() {
    let h = Harness::new(None).await;
    let _obs = h.accept().await;
    h.stop().await;
}

#[tokio::test]
async fn missing_password_never_identifies_or_enables_actions() {
    let mut h = Harness::new(None).await;
    h.accept().await.require_password().await;
    let reply = h.invoke("obs.stream.start", json!({})).await;
    assert!(matches!(
        within(reply).await.unwrap(),
        ActionPhase::Failed { .. }
    ));
    h.stop().await;
}

#[tokio::test]
async fn nullable_scene_and_input_changes_refresh_without_losing_other_state() {
    let mut h = Harness::new(Some("configured")).await;
    let mut obs = h.accept().await;
    obs.hello(false).await;
    obs.exchange(
        "GetSceneList",
        json!({}),
        json!({"currentProgramSceneName":null, "scenes":[]}),
    )
    .await;
    obs.exchange("GetStreamStatus", json!({}), json!({"outputActive":true}))
        .await;
    obs.event("StreamStateChanged", 64, json!({"outputActive":false}))
        .await;
    obs.exchange("GetRecordStatus", json!({}), json!({"outputActive":true}))
        .await;
    obs.exchange("GetSpecialInputs", json!({}), json!({"mic1":null}))
        .await;
    let state = h.snapshot().await;
    assert_eq!(state["obs.scene"], StateValue::Unknown);
    assert_eq!(state["obs.streaming"], StateValue::Known(json!(false)));
    obs.event("InputCreated", 8, json!({"inputName":"Studio mic"}))
        .await;
    obs.snapshot(true).await;
    assert_eq!(
        h.changed().await.unwrap()["obs.muted"],
        StateValue::Known(json!(true))
    );
    h.stop().await;
}

#[tokio::test]
async fn closing_requests_interrupts_stalled_action() {
    let mut h = Harness::new(None).await;
    let mut obs = h.accept().await;
    obs.hello(false).await;
    obs.snapshot(false).await;
    h.snapshot().await;
    let reply = h.invoke("obs.stream.start", json!({})).await;
    obs.request("StartStream", json!({})).await;
    h.stop().await;
    assert!(matches!(
        within(reply).await.unwrap(),
        ActionPhase::Failed { .. }
    ));
}
