use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_protocol::SideEffect;
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

use super::{
    ActionInvoke, ActionPhase, Arc, Catalog, Request, SecretString, StateValue, actions, mpsc,
    oneshot, run, watch,
};

type Fake = WebSocketStream<TcpStream>;
const WAIT: Duration = Duration::from_secs(4);
const TOKEN: &str = "fake-private-credential";

struct Harness {
    listener: TcpListener,
    calls: mpsc::Sender<Request>,
    states: watch::Receiver<Option<Arc<Catalog>>>,
    task: JoinHandle<()>,
}

impl Harness {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/api/websocket", listener.local_addr().unwrap());
        let (calls, requests) = mpsc::channel(8);
        let (state, states) = watch::channel(None);
        let task = tokio::spawn(run(url, SecretString::new(TOKEN), requests, state));
        Self {
            listener,
            calls,
            states,
            task,
        }
    }

    async fn accept(&self) -> Fake {
        let accepted = timeout(WAIT, self.listener.accept()).await;
        assert!(accepted.is_ok(), "connector did not open a WebSocket");
        timeout(WAIT, accept_async(accepted.unwrap().unwrap().0))
            .await
            .unwrap()
            .unwrap()
    }

    async fn subscribe(&self) -> Fake {
        let mut ws = self.accept().await;
        send(
            &mut ws,
            json!({"type":"auth_required","ha_version":"2026.1"}),
        )
        .await;
        assert_eq!(
            read(&mut ws).await,
            json!({"type":"auth","access_token":TOKEN})
        );
        send(&mut ws, json!({"type":"auth_ok"})).await;
        assert_eq!(
            read(&mut ws).await,
            json!({"id":1,"type":"subscribe_events","event_type":"state_changed"})
        );
        result(&mut ws, 1, Value::Null).await;
        assert_eq!(read(&mut ws).await, json!({"id":2,"type":"get_states"}));
        ws
    }

    async fn next(&mut self) -> Option<Arc<Catalog>> {
        timeout(WAIT, self.states.changed()).await.unwrap().unwrap();
        self.states.borrow_and_update().clone()
    }

    async fn invoke(&self, action: &str, params: Value) -> oneshot::Receiver<ActionPhase> {
        let (reply, rx) = oneshot::channel();
        let call = ActionInvoke {
            invocation: "test".into(),
            action: action.into(),
            params,
        };
        self.calls.send((call, reply)).await.unwrap();
        rx
    }

    async fn stop(self) {
        drop(self.calls);
        timeout(WAIT, self.task).await.unwrap().unwrap();
        assert!(self.states.borrow().is_none());
    }
}

async fn send(ws: &mut Fake, msg: Value) {
    ws.send(Message::text(msg.to_string())).await.unwrap();
}

async fn result(ws: &mut Fake, id: u64, value: Value) {
    send(
        ws,
        json!({"id":id,"type":"result","success":true,"result":value}),
    )
    .await;
}

async fn read(ws: &mut Fake) -> Value {
    let msg = timeout(WAIT, ws.next()).await.unwrap().unwrap().unwrap();
    serde_json::from_str(msg.to_text().unwrap()).unwrap()
}

async fn change(ws: &mut Fake, id: &str, value: Option<&str>) {
    let new_state = value.map(|v| json!({"entity_id":id,"state":v}));
    send(
        ws,
        json!({"type":"event","id":1,"event":{
            "event_type":"state_changed","data":{"entity_id":id,"new_state":new_state}
        }}),
    )
    .await;
}

async fn failed(rx: oneshot::Receiver<ActionPhase>) {
    let phase = timeout(WAIT, rx).await.unwrap().unwrap();
    assert!(matches!(phase, ActionPhase::Failed { reason } if !reason.contains(TOKEN)));
}

fn toggle() -> Value {
    json!({"domain":"light","service":"toggle","target":{"entity_id":"light.desk"}})
}

#[test]
fn declares_a_network_service_call_with_a_closed_schema() {
    let actions = actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].id, "call_service");
    assert_eq!(actions[0].side_effect, SideEffect::Network);
    let schema = &actions[0].params_schema;
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], json!(["domain", "service"]));
    assert_eq!(schema["properties"]["service_data"]["type"], "object");
    assert!(schema["properties"]["domain"]["pattern"].is_string());
}

#[tokio::test]
async fn merges_snapshot_races_and_tracks_changes_without_exposing_attributes() {
    let mut hub = Harness::start().await;
    let mut ws = hub.subscribe().await;
    change(&mut ws, "sensor.co2", Some("571")).await;
    change(&mut ws, "light.old", None).await;
    change(&mut ws, "light.new", Some("on")).await;
    result(
        &mut ws,
        2,
        json!([
            {"entity_id":"sensor.co2","state":"570","attributes":{"id":TOKEN}},
            {"entity_id":"light.old","state":"off"},
            {"entity_id":"light.desk","state":"off"},
            {"entity_id":"sensor.temp","state":"-12.5"},
            {"entity_id":"sensor.missing","state":"unavailable"},
            {"entity_id":"sensor.unknown","state":"unknown"},
            {"entity_id":"input_text.code","state":"0042"},
            {"entity_id":"person.j","state":"home"}
        ]),
    )
    .await;
    let initial = hub.next().await.unwrap();
    assert_eq!(initial.len(), 8);
    assert_eq!(initial["sensor.co2"], StateValue::Known(json!(571)));
    assert_eq!(initial["sensor.temp"], StateValue::Known(json!(-12.5)));
    assert_eq!(initial["light.desk"], StateValue::Known(json!(false)));
    assert_eq!(initial["light.new"], StateValue::Known(json!(true)));
    assert_eq!(initial["sensor.missing"], StateValue::Unknown);
    assert_eq!(initial["sensor.unknown"], StateValue::Unknown);
    assert_eq!(initial["input_text.code"], StateValue::Known(json!("0042")));
    assert_eq!(initial["person.j"], StateValue::Known(json!("home")));
    assert!(!initial.contains_key("light.old"));

    change(&mut ws, "light.desk", Some("off")).await;
    // A reply after the duplicate is a barrier: the change was processed.
    let reply = hub.invoke("call_service", toggle()).await;
    let call = read(&mut ws).await;
    result(&mut ws, call["id"].as_u64().unwrap(), Value::Null).await;
    assert_eq!(
        timeout(WAIT, reply).await.unwrap().unwrap(),
        ActionPhase::Done
    );
    assert!(!hub.states.has_changed().unwrap());
    change(&mut ws, "light.desk", Some("on")).await;
    assert_eq!(
        hub.next().await.unwrap()["light.desk"],
        StateValue::Known(json!(true))
    );
    assert_eq!(initial["light.desk"], StateValue::Known(json!(false)));
    change(&mut ws, "sensor.co2", None).await;
    assert!(!hub.next().await.unwrap().contains_key("sensor.co2"));
    hub.stop().await;
}

#[tokio::test]
async fn validates_before_dispatch_and_matches_interleaved_service_results() {
    let mut hub = Harness::start().await;
    let mut ws = hub.subscribe().await;
    result(&mut ws, 2, json!([])).await;
    assert!(hub.next().await.unwrap().is_empty());
    failed(hub.invoke("other", toggle()).await).await;
    for bad in [
        json!(["light", "toggle"]),
        json!({"domain":"light","service":""}),
        json!({"domain":"light.desk","service":"toggle"}),
        json!({"domain":"light","service":"toggle","id":1}),
        json!({"domain":"light","service":"toggle","target":{"entity_id":"all"}}),
        json!({"domain":"light","service":"toggle","target":{"entity_id":"light..desk"}}),
        json!({"domain":"light","service":"toggle","service_data":[]}),
        json!({"domain":"light","service":"toggle","service_data":{"v":"x".repeat(65536)}}),
    ] {
        failed(hub.invoke("call_service", bad).await).await;
    }
    let params = json!({"domain":"light","service":"turn_on","target":{"entity_id":"light.desk"},
        "service_data":{"brightness":100,"rgb_color":[1,2,3]}});
    let first = hub.invoke("call_service", params.clone()).await;
    let second = hub.invoke("call_service", toggle()).await;
    let mut sent = read(&mut ws).await;
    assert_eq!(sent["type"], "call_service");
    let id = sent["id"].as_u64().unwrap();
    sent.as_object_mut().unwrap().remove("type");
    sent.as_object_mut().unwrap().remove("id");
    assert_eq!(sent, params);
    let id2 = read(&mut ws).await["id"].as_u64().unwrap();
    assert!(id2 > id);
    change(&mut ws, "binary_sensor.motion", Some("on")).await;
    assert_eq!(
        hub.next().await.unwrap()["binary_sensor.motion"],
        StateValue::Known(json!(true))
    );
    result(&mut ws, id2, json!({"context":{}})).await;
    assert_eq!(
        timeout(WAIT, second).await.unwrap().unwrap(),
        ActionPhase::Done
    );
    send(
        &mut ws,
        json!({"type":"result","success":false,"id":id,"error":{"message":TOKEN}}),
    )
    .await;
    failed(first).await;
    hub.stop().await;
}

#[tokio::test]
async fn rejects_offline_fails_lost_calls_and_resyncs_without_replay() {
    let mut hub = Harness::start().await;
    let mut ws = hub.subscribe().await;
    failed(hub.invoke("call_service", toggle()).await).await;
    result(
        &mut ws,
        2,
        json!([{"entity_id":"light.desk","state":"off"}]),
    )
    .await;
    assert!(hub.next().await.is_some());
    let lost = hub.invoke("call_service", toggle()).await;
    assert_eq!(read(&mut ws).await["type"], "call_service");
    drop(ws);
    failed(lost).await;
    assert!(hub.next().await.is_none());
    failed(hub.invoke("call_service", toggle()).await).await;
    let mut ws = hub.subscribe().await;
    result(&mut ws, 2, json!([])).await;
    assert!(hub.next().await.unwrap().is_empty());
    let pending = hub
        .invoke("call_service", json!({"domain":"scene","service":"reload"}))
        .await;
    assert_eq!(read(&mut ws).await["service"], "reload");
    hub.stop().await;
    failed(pending).await;
}

#[tokio::test]
async fn stops_while_waiting_for_authentication() {
    let hub = Harness::start().await;
    let _ws = hub.accept().await;
    failed(hub.invoke("call_service", toggle()).await).await;
    hub.stop().await;
}

#[tokio::test]
async fn expired_service_replies_are_ignored_and_a_dead_socket_goes_offline() {
    use tokio::time::{advance, pause, resume};

    let mut hub = Harness::start().await;
    let mut ws = hub.subscribe().await;
    result(&mut ws, 2, json!([])).await;
    assert!(hub.next().await.is_some());
    let first = hub.invoke("call_service", toggle()).await;
    let expired = read(&mut ws).await["id"].as_u64().unwrap();
    pause();
    advance(Duration::from_secs(16)).await;
    resume();
    failed(first).await;
    let second = hub.invoke("call_service", toggle()).await;
    let live = read(&mut ws).await["id"].as_u64().unwrap();
    result(&mut ws, expired, Value::Null).await;
    send(&mut ws, json!({"id":live,"type":"result","success":false})).await;
    failed(second).await;
    pause();
    advance(Duration::from_secs(5)).await;
    resume();
    assert!(matches!(
        timeout(WAIT, ws.next()).await.unwrap(),
        Some(Ok(Message::Ping(_)))
    ));
    pause();
    advance(Duration::from_secs(21)).await;
    resume();
    assert!(hub.next().await.is_none());
    hub.stop().await;
}

#[tokio::test]
async fn older_events_do_not_override_newer_snapshots_and_malformed_deltas_resync() {
    let mut hub = Harness::start().await;
    let mut ws = hub.subscribe().await;
    send(
        &mut ws,
        json!({"type":"event","id":1,"event":{
            "event_type":"state_changed","data":{"entity_id":"light.desk","new_state":{
                "entity_id":"light.desk","state":"off","last_updated":"2026-07-01T10:00:00+00:00"
            }}
        }}),
    )
    .await;
    result(
        &mut ws,
        2,
        json!([{
            "entity_id":"light.desk","state":"on","last_updated":"2026-07-01T10:01:00+00:00"
        }]),
    )
    .await;
    assert_eq!(
        hub.next().await.unwrap()["light.desk"],
        StateValue::Known(json!(true))
    );
    send(
        &mut ws,
        json!({"type":"event","id":1,"event":{
            "event_type":"state_changed","data":{"entity_id":"light.desk"}
        }}),
    )
    .await;
    assert!(hub.next().await.is_none());
    hub.stop().await;
}

#[tokio::test]
async fn refuses_redirects_and_invalid_upgrade_before_authentication() {
    use tokio_tungstenite::{accept_hdr_async, tungstenite::http::Response};

    let hub = Harness::start().await;
    let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let accepted = timeout(WAIT, hub.listener.accept()).await;
    assert!(accepted.is_ok());
    let redirect = Response::builder()
        .status(302)
        .header(
            "Location",
            format!("http://{}/ws", other.local_addr().unwrap()),
        )
        .body(None)
        .unwrap();
    let rejected = accept_hdr_async(accepted.unwrap().unwrap().0, |_: &_, _| Err(redirect)).await;
    assert!(rejected.is_err());
    let retry = tokio::select! {
        _ = other.accept() => None,
        retry = timeout(WAIT, hub.listener.accept()) => Some(retry.unwrap().unwrap().0)
    };
    assert!(retry.is_some(), "followed HTTP redirect");
    let mut invalid = accept_hdr_async(retry.unwrap(), |_: &_, mut resp: Response<()>| {
        resp.headers_mut()
            .insert("Sec-WebSocket-Accept", "wrong".parse().unwrap());
        Ok(resp)
    })
    .await
    .unwrap();
    let _ = invalid
        .send(Message::text(r#"{"type":"auth_required"}"#))
        .await;
    assert!(!matches!(
        timeout(WAIT, invalid.next()).await.unwrap(),
        Some(Ok(Message::Text(_)))
    ));
    hub.stop().await;
}
