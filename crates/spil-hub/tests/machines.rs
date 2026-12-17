#![allow(clippy::unwrap_used, clippy::panic)]
//! A dual-boot group and two independent browser surfaces over real sockets.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_hub::{AppState, app};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

async fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = AppState::open(":memory:")
        .await
        .unwrap()
        .with_pc(
            vec!["linux".into(), "win".into()],
            spil_protocol::SecretString::new(TOKEN),
            Default::default(),
        )
        .unwrap();
    tokio::spawn(async move { axum::serve(listener, app(state)).await.unwrap() });
    format!("ws://{address}")
}

struct Peer(WebSocketStream<MaybeTlsStream<TcpStream>>);

impl Peer {
    async fn connect(url: &str) -> Self {
        let result = connect_async(url).await;
        assert!(result.is_ok(), "{result:?}");
        Self(result.unwrap().0)
    }

    async fn send(&mut self, data: Value) {
        self.0.send(Message::text(data.to_string())).await.unwrap();
    }

    async fn next(&mut self) -> Value {
        let msg = timeout(Duration::from_secs(3), self.0.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        serde_json::from_str(msg.to_text().unwrap()).unwrap()
    }

    async fn until(&mut self, method: &str) -> Value {
        for _ in 0..12 {
            let frame = self.next().await;
            if frame["method"] == method {
                return frame;
            }
        }
        panic!("no {method}");
    }

    async fn hello(&mut self, machine: &str, token: &str) -> Value {
        self.send(json!({"jsonrpc":"2.0","id":1,"method":"session.hello","params":{
            "role":"agent","kind":machine,"protocol_version":1,"node_version":"0.1.0",
            "credential":{"type":"bearer","token":token},
            "capabilities":{"actions":[{"id":"media.play_pause","title":"Play","params_schema":{},"side_effect":"local"}],
                "state":[{"key":"os","ty":{"type":"string"}},{"key":"volume","ty":{"type":"number"}}]}
        }})).await;
        self.next().await
    }

    async fn snapshot(&mut self, machine: &str, seq: u64, level: f64) {
        let request = self.next().await;
        assert_eq!(request["method"], "state.snapshot");
        assert_eq!(request["params"]["stream"], machine);
        self.send(json!({"jsonrpc":"2.0","id":request["id"],"result":{
            "stream":machine,"seq":seq,"entries":{"os":{"status":"known","value":"linux"},
            "volume":{"status":"known","value":level}}
        }}))
        .await;
    }

    async fn agent(url: &str, machine: &str) -> Self {
        let mut peer = Self::connect(&format!("{url}/agent")).await;
        let reply = peer.hello(machine, TOKEN).await;
        assert_eq!(reply["result"]["node_id"], machine, "{reply}");
        assert_eq!(reply["result"]["scopes"], json!(["agent"]));
        peer.snapshot(machine, 0, 0.5).await;
        peer
    }

    async fn screen(url: &str) -> Self {
        let mut peer = Self::connect(&format!("{url}/ws")).await;
        peer.send(json!({"jsonrpc":"2.0","id":1,"method":"session.hello","params":{
            "role":"surface","kind":"web-pc","protocol_version":1,"node_version":"0.1.0",
            "capabilities":{"surfaces":[{"id":"tablet","kind":"web-pc","grid":{"cols":2,"rows":1},
            "display":{"type":"rich"},"controls":[{"id":"play","at":{"col":0,"row":0},"kind":"button"},
            {"id":"previous","at":{"col":1,"row":0},"kind":"button"}]}]}
        }})).await;
        assert_eq!(
            peer.next().await["result"]["scopes"],
            json!(["surface:press"])
        );
        peer.send(
            json!({"jsonrpc":"2.0","id":2,"method":"state.snapshot","params":{"stream":"pc"}}),
        )
        .await;
        let snapshot = peer.next().await;
        assert_eq!(
            snapshot["result"]["entries"]["machine"]["status"], "unknown",
            "{snapshot}"
        );
        let render = peer.next().await;
        assert_eq!(
            render["params"]["controls"][0]["content"]["available"],
            false
        );
        peer
    }

    async fn expect_active(&mut self, name: &str) {
        let delta = self.until("state.delta").await;
        assert_eq!(
            delta["params"]["changes"]["machine"]["value"], name,
            "{delta}"
        );
    }

    async fn tap(&mut self) {
        for kind in ["down", "up"] {
            self.send(json!({"jsonrpc":"2.0","method":"input.event","params":{
                "surface":"tablet","control":"play","event":{"type":kind}
            }}))
            .await;
        }
    }
}

#[tokio::test]
async fn pc_mode_rejects_browser_agents_and_dns_rebinding() {
    let url = server().await;
    for (path, authority) in [
        ("agent", url.trim_start_matches("ws://")),
        ("ws", "other.invalid"),
    ] {
        let mut req = format!("{url}/{path}").into_client_request().unwrap();
        req.headers_mut().insert("host", authority.parse().unwrap());
        req.headers_mut()
            .insert("origin", format!("http://{authority}").parse().unwrap());
        assert!(
            matches!(connect_async(req).await,Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status()==403)
        );
    }
}

#[tokio::test]
async fn agent_requires_bearer_named_member_and_unique_connection() {
    let url = server().await;
    let _active = Peer::agent(&url, "linux").await;
    for (name, secret) in [("win", "wrong"), ("elsewhere", TOKEN), ("linux", TOKEN)] {
        let mut peer = Peer::connect(&format!("{url}/agent")).await;
        let response = peer.hello(name, secret).await;
        assert!(response["error"].is_object(), "{response}");
        assert!(!response.to_string().contains(secret));
    }
}

#[tokio::test]
async fn group_follows_priority_broadcasts_actions_and_never_replays_on_failover() {
    let url = server().await;
    let mut a = Peer::screen(&url).await;
    let mut b = Peer::screen(&url).await;
    let mut win = Peer::agent(&url, "win").await;
    a.expect_active("win").await;
    b.expect_active("win").await;
    let render = a.until("render.diff").await;
    assert_eq!(
        render["params"]["controls"][0]["content"]["available"],
        true
    );
    let mut linux = Peer::agent(&url, "linux").await;
    a.expect_active("linux").await;
    b.expect_active("linux").await;
    a.tap().await;
    let request = linux.next().await;
    assert_eq!(request["method"], "action.invoke");
    let action = &request["params"];
    assert_eq!(action["action"], "media.play_pause");
    assert_eq!(action["params"], json!({}));
    let id = &action["invocation"];
    linux
        .send(json!({"jsonrpc":"2.0","id":request["id"],"result":{"invocation":id}}))
        .await;
    for phase in ["accepted", "running", "done"] {
        linux
            .send(
                json!({"jsonrpc":"2.0","method":"action.lifecycle","params":{
                    "invocation":id,"phase":{"type":phase}
                }}),
            )
            .await;
        for screen in [&mut a, &mut b] {
            let event = screen.until("action.lifecycle").await;
            assert_eq!(event["params"]["invocation"], *id);
            assert_eq!(event["params"]["phase"]["type"], phase);
        }
    }
    b.tap().await;
    let abandoned = linux.next().await;
    linux.0.close(None).await.unwrap();
    for screen in [&mut a, &mut b] {
        let accepted = screen.until("action.lifecycle").await;
        assert_eq!(accepted["params"]["phase"]["type"], "accepted");
        let failed = screen.until("action.lifecycle").await;
        assert_eq!(failed["params"]["phase"]["type"], "failed");
        screen.expect_active("win").await;
    }
    a.tap().await;
    let fresh = win.next().await;
    assert_eq!(fresh["method"], "action.invoke");
    assert_ne!(
        fresh["params"]["invocation"],
        abandoned["params"]["invocation"]
    );
}

#[tokio::test]
async fn press_started_on_another_machine_cannot_cross_the_switch() {
    let url = server().await;
    let mut screen = Peer::screen(&url).await;
    let _win = Peer::agent(&url, "win").await;
    screen.expect_active("win").await;
    screen.until("render.diff").await;
    let barrier = json!({"jsonrpc":"2.0","id":"barrier","method":"unknown"});
    let mut input = json!({"jsonrpc":"2.0","method":"input.event","params":{
        "surface":"tablet","control":"play","event":{"type":"down"}
    }});
    screen.send(input.clone()).await;
    screen.send(barrier.clone()).await;
    assert_eq!(screen.next().await["id"], "barrier");
    let mut linux = Peer::agent(&url, "linux").await;
    screen.expect_active("linux").await;
    input["params"]["event"]["type"] = json!("up");
    screen.send(input).await;
    screen.send(barrier).await;
    assert_eq!(screen.next().await["id"], "barrier");
    assert!(
        timeout(Duration::from_millis(100), linux.0.next())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn gaps_invalidate_state_until_resnapshot_and_unsafe_integers_disconnect() {
    let url = server().await;
    let mut screen = Peer::screen(&url).await;
    let mut agent = Peer::agent(&url, "linux").await;
    screen.expect_active("linux").await;
    for seq in [1, 1, 3] {
        agent
            .send(json!({"jsonrpc":"2.0","method":"state.delta","params":{
                "stream":"linux","seq":seq,"changes":{"volume":{"status":"known","value":0.2}}
            }}))
            .await;
    }
    let change = screen.until("state.delta").await;
    assert_eq!(change["params"]["changes"]["volume"]["value"], 0.2);
    let gap = screen.until("state.delta").await;
    assert_eq!(gap["params"]["changes"]["volume"]["status"], "unknown");
    agent.snapshot("linux", 4, 0.75).await;
    screen.expect_active("linux").await;
    agent
        .send(json!({"jsonrpc":"2.0","method":"state.delta","params":{
            "stream":"linux","seq":9007199254740992_u64,"changes":{}
        }}))
        .await;
    let offline = screen.until("state.delta").await;
    assert_eq!(offline["params"]["changes"]["machine"]["status"], "unknown");
}
