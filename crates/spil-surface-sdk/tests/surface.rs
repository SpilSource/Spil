#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_pki::HubIdentity;
use spil_protocol::{
    ControlContent, ControlId, InputKind, SecretString, SurfaceDecl,
    methods::{LayoutInfo, LayoutSelect},
};
use spil_surface_sdk::{Failure, InputError, Render, SurfaceClient};
use tokio::{
    io::{AsyncRead, AsyncWrite, DuplexStream},
    net::{TcpListener, TcpStream},
    sync::watch,
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
        protocol::Role,
    },
};

const WAIT: Duration = Duration::from_secs(3);

fn manifest() -> SurfaceDecl {
    serde_json::from_value(json!({
        "id":"pad","kind":"terminal","grid":{"cols":2,"rows":1},"display":{"type":"rich"},
        "controls":[
            {"id":"a","kind":"button","at":{"col":0,"row":0}},
            {"id":"b","kind":"button","at":{"col":1,"row":0}}
        ]
    }))
    .unwrap()
}

fn token() -> SecretString {
    SecretString::new("test-secret")
}

async fn pair() -> (SurfaceClient, Hub<DuplexStream>) {
    let (a, b) = tokio::io::duplex(8192);
    let socket = WebSocketStream::from_raw_socket(a, Role::Client, None).await;
    let server = WebSocketStream::from_raw_socket(b, Role::Server, None).await;
    (
        SurfaceClient::from_socket(socket, token(), manifest()).unwrap(),
        Hub(server),
    )
}

struct Hub<S>(WebSocketStream<S>);

impl<S: AsyncRead + AsyncWrite + Unpin> Hub<S> {
    async fn read(&mut self) -> Value {
        let next = timeout(WAIT, self.0.next()).await;
        assert!(
            matches!(next, Ok(Some(Ok(Message::Text(_))))),
            "expected a JSON-RPC message"
        );
        serde_json::from_str(next.unwrap().unwrap().unwrap().to_text().unwrap()).unwrap()
    }

    async fn send(&mut self, mut value: Value) {
        value["jsonrpc"] = json!("2.0");
        self.0.send(Message::text(value.to_string())).await.unwrap();
    }

    async fn welcome(&mut self, scope: &str, version: u32) {
        let req = self.read().await;
        assert_eq!(req["jsonrpc"], "2.0");
        assert_eq!(req["method"], "session.hello");
        let hello = &req["params"];
        assert_eq!(hello["role"], "surface");
        assert_eq!(hello["kind"], "terminal");
        assert_eq!(hello["protocol_version"], 1);
        assert_eq!(hello["capabilities"]["surfaces"], json!([manifest()]));
        assert_eq!(
            hello["credential"],
            json!({"type":"bearer","token":"test-secret"})
        );
        self.send(json!({"id":req["id"],"result":{
            "negotiated_version":version,"node_id":"device","scopes":[scope],
            "hub_id":"hub","hub_version":"1"
        }}))
        .await;
    }

    async fn snapshot(&mut self) {
        let req = self.read().await;
        assert_eq!(req["method"], "state.snapshot");
        assert_eq!(req["params"], json!({"stream":"layout"}));
        self.send(json!({"id":req["id"],"result":{"stream":"layout","entries":{},"seq":0}}))
            .await;
        self.layout("Home").await;
    }

    async fn layout(&mut self, title: &str) {
        let mut info = json!(LayoutInfo {
            title: title.into(),
            ..Default::default()
        });
        info["future_field"] = json!(42);
        self.send(json!({"method":"layout.changed","params":info}))
            .await;
    }

    async fn diff(&mut self, seq: u64, controls: Value) {
        self.send(json!({"method":"render.diff","params":{"seq":seq,"surface":"pad","controls":controls}})).await;
    }

    async fn full(&mut self, seq: u64) {
        self.diff(seq,json!([
            {"control":"a","content":{"type":"rich","label":"A","active":false,"tone":"neutral","available":true,"activity":"idle"}},
            {"control":"b","content":{"type":"clear"}},
            {"control":"unlisted","content":{"type":"clear"}}
        ])).await;
    }

    async fn ready(&mut self) {
        self.welcome("surface:press", 1).await;
        self.snapshot().await;
        self.full(1).await;
    }

    async fn event(&mut self, id: &str, kind: &str) {
        assert_eq!(
            self.read().await,
            json!({"jsonrpc":"2.0","method":"input.event","params":{
                "surface":"pad","control":id,"event":{"type":kind}
            }})
        );
    }
}

async fn wait(rx: &mut watch::Receiver<Render>, predicate: impl Fn(&Render) -> bool) -> Render {
    let state = timeout(WAIT, rx.wait_for(predicate)).await;
    assert!(matches!(state, Ok(Ok(_))), "expected render state");
    state.unwrap().unwrap().clone()
}

#[tokio::test]
async fn render_is_cumulative_and_input_is_limited_to_declared_controls() {
    let (client, mut hub) = pair().await;
    assert!(!format!("{client:?}").contains("test-secret"));
    let mut rx = client.watch();
    hub.welcome("surface:press", 1).await;
    hub.snapshot().await;
    assert_eq!(client.try_tap("a"), Err(InputError::Offline));
    hub.full(1).await;
    let view = wait(&mut rx, Render::online).await;
    assert_eq!(view.controls.len(), 2);
    assert_eq!(view.layout.unwrap().title, "Home");
    hub.layout("New title").await;
    wait(&mut rx, |s| {
        s.layout.as_ref().is_some_and(|l| l.title == "New title")
    })
    .await;
    hub.send(json!({"method":"other.metadata","params":{}}))
        .await;
    hub.send(json!({"method":"render.diff","params":{"surface":"other","seq":5,"controls":[]}}))
        .await;
    hub.diff(
        2,
        json!([{"control":"unlisted","content":{"type":"clear"}}]),
    )
    .await;
    hub.diff(2, json!([{"control":"a","content":{"type":"clear"}}]))
        .await;
    hub.diff(
        3,
        json!([{"control":"b","content":{"type":"led","on":true}}]),
    )
    .await;
    let next = wait(&mut rx, |s| s.seq == 3).await;
    assert_eq!(next.controls.len(), 2);
    assert!(matches!(
        next.controls[&ControlId::from("a")],
        ControlContent::Rich(_)
    ));
    assert_eq!(
        next.controls[&ControlId::from("b")],
        ControlContent::Led { on: true }
    );
    assert_eq!(
        client.input("unlisted", InputKind::Down).await,
        Err(InputError::UnknownControl)
    );
    assert_eq!(client.try_tap("unlisted"), Err(InputError::UnknownControl));
    client.input("a", InputKind::Down).await.unwrap();
    client.input("a", InputKind::Up).await.unwrap();
    client.tap("b").await.unwrap();
    client.select(LayoutSelect::Home).await.unwrap();
    hub.event("a", "down").await;
    hub.event("a", "up").await;
    hub.event("b", "down").await;
    hub.event("b", "up").await;
    assert_eq!(
        hub.read().await,
        json!({"jsonrpc":"2.0","method":"layout.select","params":{"type":"home"}})
    );
}

#[tokio::test]
async fn gap_suspends_input_and_resubscribes_before_accepting_a_new_baseline() {
    let (client, mut hub) = pair().await;
    let mut rx = client.watch();
    hub.ready().await;
    wait(&mut rx, Render::online).await;
    hub.diff(3, json!([])).await;
    hub.full(4).await;
    hub.snapshot().await;
    assert_eq!(client.tap("a").await, Err(InputError::Offline));
    hub.full(5).await;
    assert_eq!(wait(&mut rx, Render::online).await.seq, 5);
    client.try_tap("b").unwrap();
    hub.event("b", "down").await;
    hub.event("b", "up").await;
}

#[tokio::test]
async fn requires_press_scope_and_a_supported_negotiated_version() {
    for (scope, version, error) in [
        ("admin", 1, Failure::Scope),
        ("surface:press", 2, Failure::Protocol),
    ] {
        let (client, mut hub) = pair().await;
        hub.welcome(scope, version).await;
        wait(&mut client.watch(), |s| s.error == Some(error)).await;
        assert!(!matches!(hub.0.next().await, Some(Ok(Message::Text(_)))));
    }
}

#[tokio::test]
async fn rejects_insecure_addresses_bad_pins_and_invalid_manifests() {
    let pin = "f".repeat(64);
    for address in [
        "ws://localhost",
        "https://user:pass@localhost",
        "wss://localhost/ws",
        "wss://localhost/?secret",
    ] {
        assert!(SurfaceClient::connect(address, &pin, token(), manifest()).is_err());
    }
    assert!(SurfaceClient::connect("localhost:7420", "oops", token(), manifest()).is_err());
    let mut invalid = manifest();
    invalid.controls[1].id = "a".into();
    assert!(SurfaceClient::connect("localhost:7420", &pin, token(), invalid).is_err());
}

async fn accept(listener: &TcpListener, tls: &TlsAcceptor) -> Hub<TlsStream<TcpStream>> {
    let tcp = timeout(WAIT, listener.accept()).await.unwrap().unwrap().0;
    let stream = tls.accept(tcp).await.unwrap();
    let socket = accept_hdr_async(stream, |req: &Request, response: Response| {
        assert_eq!(req.uri(), "/surface");
        assert!(!req.headers().contains_key("origin"));
        Ok(response)
    })
    .await
    .unwrap();
    Hub(socket)
}

#[tokio::test]
async fn pinned_wss_reconnects_with_new_hello_snapshot_and_no_old_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let identity = HubIdentity::open(dir.path(), &[], None).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let tls = TlsAcceptor::from(Arc::new(identity.server_config().unwrap()));
    let wrong = SurfaceClient::connect(&addr, &"0".repeat(64), token(), manifest()).unwrap();
    let tcp = timeout(WAIT, listener.accept()).await.unwrap().unwrap().0;
    assert!(tls.accept(tcp).await.is_err());
    wait(&mut wrong.watch(), |s| s.error == Some(Failure::Transport)).await;
    drop(wrong);

    let client = SurfaceClient::connect(
        &format!("https://{addr}"),
        &identity.fingerprint(),
        token(),
        manifest(),
    )
    .unwrap();
    let mut rx = client.watch();
    let mut first = accept(&listener, &tls).await;
    first.ready().await;
    wait(&mut rx, Render::online).await;
    first.0.close(None).await.unwrap();
    wait(&mut rx, |s| !s.online()).await;
    assert_eq!(client.try_tap("a"), Err(InputError::Offline));
    let mut next = accept(&listener, &tls).await;
    next.welcome("surface:press", 1).await;
    next.snapshot().await;
    assert_eq!(client.tap("a").await, Err(InputError::Offline));
    next.full(1).await;
    wait(&mut rx, Render::online).await;
    client.tap("b").await.unwrap();
    next.event("b", "down").await;
    next.event("b", "up").await;
}
