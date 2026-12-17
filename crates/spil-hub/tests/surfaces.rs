#![allow(clippy::unwrap_used, clippy::panic)]
//! Live WebSocket clients exercise the same handshake and press flow as the web deck.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_hub::{AppState, app};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

struct Surface(WebSocketStream<MaybeTlsStream<TcpStream>>);

async fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app(AppState::open(":memory:").await.unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("ws://{address}/ws")
}

fn declaration(id: &str) -> Value {
    json!({
        "id": id, "kind": "web", "display": {"type":"rich"}, "grid":{"cols":2,"rows":1},
        "controls":[
            {"id":"camera","at":{"col":1,"row":0},"kind":"button"},
            {"id":"mute","at":{"col":0,"row":0},"kind":"button"}
        ]
    })
}

fn hello(id: &str) -> Value {
    json!({
        "jsonrpc":"2.0", "id":"join", "method":"session.hello",
        "params":{"role":"surface","kind":"web","protocol_version":1,
                  "node_version":"0.1.0", "capabilities":{"surfaces":[declaration(id)]}}
    })
}

impl Surface {
    async fn connect(url: &str) -> Self {
        let result = connect_async(url).await;
        assert!(result.is_ok(), "WebSocket upgrade failed: {result:?}");
        Self(result.unwrap().0)
    }

    async fn send(&mut self, message: Value) {
        self.0
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }

    async fn next(&mut self) -> Value {
        let frame = timeout(Duration::from_secs(5), self.0.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        serde_json::from_str(frame.to_text().unwrap()).unwrap()
    }

    async fn join(&mut self, name: &str) -> Value {
        self.send(hello(name)).await;
        let welcome = self.next().await;
        assert_eq!(welcome["id"], "join");
        assert_eq!(welcome["result"]["negotiated_version"], 1);
        assert_eq!(welcome["result"]["scopes"], json!(["surface:press"]));
        welcome["result"].clone()
    }

    async fn snapshot(&mut self, surface: &str, active: bool) -> u64 {
        self.send(
            json!({"jsonrpc":"2.0","id":2,"method":"state.snapshot","params":{"stream":"mock"}}),
        )
        .await;
        let response = self.next().await;
        assert_eq!(response["id"], 2);
        let snapshot = &response["result"];
        assert_eq!(
            snapshot["entries"]["mic"],
            json!({"status":"known","value":active})
        );
        let render = self.next().await;
        assert_eq!(render["method"], "render.diff");
        assert_eq!(render["params"]["surface"], surface);
        let controls = render["params"]["controls"].as_array().unwrap();
        assert_eq!(controls.len(), 2);
        let mic = controls.iter().find(|c| c["control"] == "mute").unwrap();
        assert_eq!(mic["content"]["label"], "Microphone");
        assert_eq!(mic["content"]["active"], active);
        snapshot["seq"].as_u64().unwrap()
    }

    async fn input(&mut self, surface: &str, control: &str, kind: &str) {
        self.send(json!({"jsonrpc":"2.0","method":"input.event","params":{
            "surface":surface, "control":control, "event":{"type":kind}
        }}))
        .await;
    }

    async fn reflected(&mut self, surface: &str) -> String {
        let mut phases = Vec::new();
        let mut invocation = None;
        let mut delta = false;
        let mut renders = Vec::new();
        for _ in 0..6 {
            let frame = self.next().await;
            let params = &frame["params"];
            match frame["method"].as_str().unwrap() {
                "action.lifecycle" => {
                    let id = params["invocation"].as_str().unwrap();
                    assert_eq!(invocation.get_or_insert_with(|| id.to_owned()), id);
                    phases.push(params["phase"]["type"].clone());
                }
                "state.delta" => {
                    assert_eq!(params["stream"], "mock");
                    assert_eq!(params["seq"], 1);
                    assert_eq!(
                        params["changes"],
                        json!({"mic":{"status":"known","value":true}})
                    );
                    delta = true;
                }
                "render.diff" => {
                    assert_eq!(params["surface"], surface);
                    assert_eq!(params["seq"], renders.len() + 2);
                    assert_eq!(params["controls"].as_array().unwrap().len(), 1);
                    let key = &params["controls"][0];
                    assert_eq!(key["control"], "mute");
                    renders.push((
                        key["content"]["activity"].clone(),
                        key["content"]["active"].clone(),
                    ));
                }
                _ => panic!("unexpected message {frame}"),
            }
        }
        assert_eq!(phases, ["accepted", "running", "done"]);
        assert!(delta);
        assert_eq!(
            renders,
            [
                (json!("pending"), json!(false)),
                (json!("done"), json!(true))
            ]
        );
        invocation.unwrap()
    }
}

#[tokio::test]
async fn one_tap_reaches_both_surfaces_once_and_late_joiners_see_current_state() {
    let url = server().await;
    let mut a = Surface::connect(&url).await;
    let mut b = Surface::connect(&url).await;
    let first = a.join("ipad").await;
    let second = b.join("browser").await;
    assert_ne!(first["node_id"], second["node_id"]);
    assert_eq!(first["hub_id"], second["hub_id"]);
    assert_eq!(a.snapshot("ipad", false).await, 0);
    assert_eq!(b.snapshot("browser", false).await, 0);
    a.input("browser", "mute", "down").await;
    a.input("browser", "mute", "up").await;
    a.input("ipad", "bogus", "down").await;
    a.input("ipad", "bogus", "up").await;
    a.input("ipad", "mute", "up").await;
    a.input("ipad", "mute", "down").await;
    a.input("ipad", "mute", "down").await;
    a.input("ipad", "mute", "up").await;
    a.input("ipad", "mute", "up").await;
    assert_eq!(a.reflected("ipad").await, b.reflected("browser").await);
    assert_eq!(a.snapshot("ipad", true).await, 1);
    let mut c = Surface::connect(&url).await;
    c.join("late").await;
    assert_eq!(c.snapshot("late", true).await, 1);
}

#[tokio::test]
async fn handshake_enforces_role_version_and_layout_before_granting_access() {
    use spil_protocol::jsonrpc::code;
    let mut s = Surface::connect(&server().await).await;
    s.send(json!({"jsonrpc":"2.0","method":"state.snapshot","id":1}))
        .await;
    assert_eq!(s.next().await["error"]["code"], code::HANDSHAKE_REQUIRED);
    for (field, value, code) in [
        ("role", json!("agent"), code::FORBIDDEN),
        (
            "protocol_version",
            json!(5),
            code::UNSUPPORTED_PROTOCOL_VERSION,
        ),
        ("capabilities", json!({}), code::INVALID_PARAMS),
    ] {
        let mut invalid = hello("a");
        invalid["params"][field] = value;
        s.send(invalid).await;
        assert_eq!(s.next().await["error"]["code"], code);
    }
    let mut invalid = hello("a");
    invalid["params"]["capabilities"]["surfaces"][0]["grid"]["cols"] = json!(1);
    s.send(invalid).await;
    assert_eq!(s.next().await["error"]["code"], code::INVALID_PARAMS);
    let mut newer = hello("a");
    newer["params"]["protocol_version"] = json!(2);
    s.send(newer).await;
    assert_eq!(s.next().await["result"]["negotiated_version"], 1);
    s.send(hello("b")).await;
    assert_eq!(s.next().await["error"]["code"], code::INVALID_REQUEST);
    s.send(json!({"jsonrpc":"2.0","id":3,"method":"action.invoke","params":{}}))
        .await;
    assert_eq!(s.next().await["error"]["code"], code::FORBIDDEN);
}

#[tokio::test]
async fn malformed_frames_and_resync_never_invoke_an_action() {
    let mut s = Surface::connect(&server().await).await;
    s.0.send(Message::text("{")).await.unwrap();
    assert_eq!(s.next().await["error"]["code"], -32700);
    s.send(json!({"jsonrpc":"1.0", "id":4,"method":"session.hello"}))
        .await;
    assert_eq!(s.next().await["error"]["code"], -32600);
    s.join("tablet").await;
    s.send(json!({"jsonrpc":"2.0","id":9,"method":"state.snapshot","params":{"stream":"unknown"}}))
        .await;
    assert_eq!(s.next().await["error"]["code"], -32602);
    assert_eq!(s.snapshot("tablet", false).await, 0);
    let mut invalid = declaration("tablet");
    invalid["controls"][0]["id"] = json!("mute");
    s.send(json!({"jsonrpc":"2.0","method":"surface.update","params":invalid}))
        .await;
    s.input("tablet", "mute", "down").await;
    s.send(json!({"jsonrpc":"2.0","method":"surface.update","params":declaration("tablet")}))
        .await;
    let refresh = s.next().await;
    assert_eq!(refresh["method"], "render.diff");
    assert_eq!(refresh["params"]["seq"], 2);
    s.input("tablet", "mute", "up").await;
    assert_eq!(s.snapshot("tablet", false).await, 0);
}

#[tokio::test]
async fn browser_origins_must_match_the_serving_host() {
    let url = server().await;
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("origin", "https://other.invalid".parse().unwrap());
    let result = connect_async(request).await;
    assert!(
        matches!(result, Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status()==403)
    );
}
