//! Cross-module protocol scenarios exercised through the JSON-RPC envelopes.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use serde_json::{Value, json};
use spil_protocol::jsonrpc::code;
use spil_protocol::methods::{
    self, ActionInvokeMethod, ActionLifecycleNotification, SessionHello, StateDeltaNotification,
    StateSnapshotMethod,
};
use spil_protocol::*;

fn wire(message: &impl serde::Serialize) -> Message {
    let text = serde_json::to_string(message).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn hello(version: u32) -> Hello {
    serde_json::from_value(json!({
        "role": "connector",
        "kind": "obs",
        "protocol_version": version,
        "node_version": "0.1.0",
        "credential": {"type": "bearer", "token": "t"}
    }))
    .unwrap()
}

/// What a hub does with an incoming `session.hello` request.
fn hub_handle_hello(msg: Message) -> Response {
    let Message::Request(req) = msg else {
        panic!("expected request")
    };
    assert_eq!(req.method, SessionHello::NAME);
    let hello = match methods::request_params::<SessionHello>(&req) {
        Ok(h) => h,
        Err(e) => return Response::failure(Some(req.id), e),
    };
    match negotiate(PROTOCOL_VERSION, hello.protocol_version) {
        Ok(negotiated_version) => methods::respond::<SessionHello>(
            req.id,
            &Welcome {
                negotiated_version,
                node_id: NodeId::new("node-1"),
                scopes: vec![Scope::Agent],
                hub_id: "hub".into(),
                hub_version: "0.1.0".into(),
            },
        )
        .unwrap(),
        Err(e) => Response::failure(
            Some(req.id),
            ErrorObject::unsupported_protocol_version(e.to_string()),
        ),
    }
}

#[test]
fn handshake_succeeds_for_current_and_previous_peer_versions() {
    for peer in [1, 2] {
        let req = methods::request::<SessionHello>(RequestId::Number(1), &hello(peer)).unwrap();
        let resp = wire(&hub_handle_hello(wire(&req)));
        let Message::Response(resp) = resp else {
            panic!("expected response")
        };
        let welcome = methods::response_result::<SessionHello>(&resp).unwrap();
        assert_eq!(welcome.negotiated_version.get(), peer.min(1));
    }
}

#[test]
fn handshake_rejects_a_peer_two_versions_away_with_a_spil_error() {
    let req = methods::request::<SessionHello>(RequestId::Number(1), &hello(3)).unwrap();
    let resp = hub_handle_hello(wire(&req));
    let err = methods::response_result::<SessionHello>(&resp).unwrap_err();
    assert_eq!(err.code, code::UNSUPPORTED_PROTOCOL_VERSION);
    assert!(err.message.contains("remote 3"), "{}", err.message);
}

#[test]
fn handshake_with_garbage_params_is_invalid_params() {
    let req = Request::new(
        RequestId::Number(1),
        "session.hello",
        Some(json!({"role": "toaster"})),
    );
    let resp = hub_handle_hello(wire(&req));
    let err = methods::response_result::<SessionHello>(&resp).unwrap_err();
    assert_eq!(err.code, code::INVALID_PARAMS);
}

fn delta(seq: u64, key: &str, value: Value) -> Notification {
    methods::notification::<StateDeltaNotification>(&StateDelta {
        stream: "obs".into(),
        seq,
        changes: BTreeMap::from([(key.to_owned(), StateValue::Known(value))]),
    })
    .unwrap()
}

#[test]
fn receiver_recovers_from_a_dropped_delta_by_requesting_a_snapshot() {
    let mut tracker = SequenceTracker::new();
    let mut state: BTreeMap<String, StateValue> = BTreeMap::new();
    let mut snapshot_requests = Vec::new();

    let snapshot = StateSnapshot {
        stream: "obs".into(),
        seq: 1,
        entries: BTreeMap::from([("scene".to_owned(), StateValue::Known(json!("A")))]),
    };
    tracker.on_snapshot(snapshot.seq);
    state.extend(snapshot.entries);

    // seq 2 is lost in transit; 3 and 4 arrive.
    for n in [delta(3, "scene", json!("C")), delta(4, "scene", json!("D"))] {
        let Message::Notification(n) = wire(&n) else {
            panic!("expected notification")
        };
        let d = methods::notification_params::<StateDeltaNotification>(&n).unwrap();
        let verdict = tracker.on_delta(d.seq);
        if verdict == DeltaVerdict::Apply {
            state.extend(d.changes);
        } else if verdict.needs_snapshot() && snapshot_requests.is_empty() {
            let req = methods::request::<StateSnapshotMethod>(
                RequestId::Number(2),
                &SnapshotRequest { stream: d.stream },
            )
            .unwrap();
            snapshot_requests.push(req);
        }
    }

    assert_eq!(
        snapshot_requests.len(),
        1,
        "one snapshot request, not one per late delta"
    );
    assert_eq!(
        state["scene"],
        StateValue::Known(json!("A")),
        "gapped deltas were not applied"
    );

    let fresh = StateSnapshot {
        stream: "obs".into(),
        seq: 5,
        entries: BTreeMap::from([("scene".to_owned(), StateValue::Unknown)]),
    };
    tracker.on_snapshot(fresh.seq);
    state = fresh.entries;
    assert_eq!(tracker.on_delta(6), DeltaVerdict::Apply);
    assert_eq!(state["scene"], StateValue::Unknown);
}

#[test]
fn invocation_lifecycle_is_validated_per_invocation() {
    let invoke = ActionInvoke {
        invocation: InvocationId::new("inv-1"),
        action: "obs.scene.switch".into(),
        params: json!({"scene": "B"}),
    };
    let req =
        methods::request::<ActionInvokeMethod>(RequestId::String("r".into()), &invoke).unwrap();
    let Message::Request(req) = wire(&req) else {
        panic!("expected request")
    };
    let received = methods::request_params::<ActionInvokeMethod>(&req).unwrap();
    let ack = ActionAck {
        invocation: received.invocation.clone(),
    };
    let resp = methods::respond::<ActionInvokeMethod>(req.id, &ack).unwrap();
    assert_eq!(
        methods::response_result::<ActionInvokeMethod>(&resp).unwrap(),
        ack
    );

    let phases = [
        ActionPhase::Accepted,
        ActionPhase::Running,
        ActionPhase::Failed {
            reason: "obs offline".into(),
        },
    ];
    let mut current: Option<ActionPhase> = None;
    for phase in phases {
        let n = methods::notification::<ActionLifecycleNotification>(&ActionLifecycle {
            invocation: ack.invocation.clone(),
            phase: phase.clone(),
            at_ms: None,
        })
        .unwrap();
        let Message::Notification(n) = wire(&n) else {
            panic!("expected notification")
        };
        let ev = methods::notification_params::<ActionLifecycleNotification>(&n).unwrap();
        if let Some(prev) = &current {
            assert!(
                prev.can_transition_to(&ev.phase),
                "{prev:?} -> {:?}",
                ev.phase
            );
        }
        current = Some(ev.phase);
    }
    let last = current.unwrap();
    assert!(last.is_terminal());
    assert!(!last.can_transition_to(&ActionPhase::Done));
}

#[test]
fn surface_declaration_in_hello_survives_the_wire_and_validates() {
    let mut h = hello(1);
    h.role = Role::Surface;
    h.capabilities.surfaces = vec![SurfaceDecl {
        id: "ipad".into(),
        kind: "web".into(),
        grid: GridSize { cols: 4, rows: 2 },
        controls: vec![ControlDecl {
            id: "b1".into(),
            kind: ControlKind::Button,
            at: GridPos::cell(0, 0),
        }],
        display: DisplayTier::Rich,
    }];
    let req = methods::request::<SessionHello>(RequestId::Number(1), &h).unwrap();
    let Message::Request(req) = wire(&req) else {
        panic!("expected request")
    };
    let back = methods::request_params::<SessionHello>(&req).unwrap();
    assert_eq!(back, h);
    assert_eq!(back.capabilities.surfaces[0].validate(), Ok(()));
}
