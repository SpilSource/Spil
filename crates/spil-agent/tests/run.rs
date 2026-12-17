#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::time::timeout;
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
    },
};

const TOKEN: &str = "0123456789abcdef0123456789ABCDEF";

fn run(hub: SocketAddr) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_spil-agent"));
    command
        .args(["run", "--machine", "desk", "--hub", &hub.to_string()])
        .env_remove("SPIL_AGENT_TOKEN")
        .kill_on_drop(true);
    command
}

#[tokio::test]
async fn token_is_required_validated_and_not_printed() {
    for token in [
        None,
        Some("short"),
        Some(&"a".repeat(129)),
        Some(&"é".repeat(32)),
        Some(&format!("{TOKEN}!")),
    ] {
        let mut command = run("127.0.0.1:1".parse().unwrap());
        if let Some(value) = token {
            command.env("SPIL_AGENT_TOKEN", value);
        }
        let output = timeout(Duration::from_secs(5), command.output())
            .await
            .unwrap()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(err.contains("SPIL_AGENT_TOKEN"));
        assert!(!token.is_some_and(|value| err.contains(value)));
    }
}

type Socket = WebSocketStream<TcpStream>;

async fn read(socket: &mut Socket) -> Value {
    // The real desktop may change focus or volume while exercising the protocol.
    loop {
        let frame = socket.next().await.unwrap().unwrap();
        let message: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
        if message["method"] != "state.delta" {
            return message;
        }
    }
}

async fn send(socket: &mut Socket, message: Value) {
    socket
        .send(Message::text(message.to_string()))
        .await
        .unwrap();
}

async fn welcome(listener: &TcpListener, node: &str, scope: &str, version: u32) -> Socket {
    let client = timeout(Duration::from_secs(5), listener.accept()).await;
    assert!(client.is_ok(), "agent did not connect");
    let mut socket = accept_hdr_async(
        client.unwrap().unwrap().0,
        |request: &Request, response: Response| {
            assert_eq!(request.uri().path(), "/agent");
            Ok(response)
        },
    )
    .await
    .unwrap();
    let hello = read(&mut socket).await;
    assert_eq!(hello["method"], "session.hello");
    let params = &hello["params"];
    assert_eq!(params["role"], "agent");
    assert_eq!(params["kind"], "desk");
    assert_eq!(params["protocol_version"], 1);
    assert!(params["capabilities"].is_object());
    assert_eq!(params["credential"]["type"], "bearer");
    assert!(params["credential"]["token"] == TOKEN);
    send(
        &mut socket,
        json!({
            "jsonrpc": "2.0", "id": hello["id"],
            "result": {"negotiated_version": version, "node_id": node, "scopes": [scope],
                       "hub_id": "hub", "hub_version": "0.1"}
        }),
    )
    .await;
    socket
}

fn snapshot(id: u32, stream: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"state.snapshot","params":{"stream":stream}})
}

#[tokio::test]
async fn authenticates_resyncs_and_reports_failure_without_action_data() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut child = run(listener.local_addr().unwrap())
        .arg("--data-dir")
        .arg(dir.path())
        .env("SPIL_AGENT_TOKEN", TOKEN)
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    timeout(Duration::from_secs(20), async {
        for (node, scope, version) in [
            ("other", "agent", 1),
            ("desk", "admin", 1),
            ("desk", "agent", 2),
        ] {
            let mut socket = welcome(&listener, node, scope, version).await;
            let _ = socket.send(Message::text(snapshot(1, "desk").to_string())).await;
            assert!(!matches!(socket.next().await, Some(Ok(Message::Text(_)))));
        }
        let mut socket = welcome(&listener, "desk", "agent", 1).await;
        send(&mut socket, snapshot(10, "other")).await;
        assert_eq!(read(&mut socket).await["error"]["code"], -32602);
        for id in [11, 12] {
            send(&mut socket, snapshot(id, "desk")).await;
            let response = read(&mut socket).await;
            assert_eq!(response["id"], id);
            assert_eq!(response["result"]["stream"], "desk");
            assert!(response["result"]["seq"].is_u64());
            assert!(response["result"]["entries"].is_object());
        }
        send(&mut socket, json!({
            "jsonrpc":"2.0","id":13,"method":"action.invoke",
            "params":{"invocation":"inv","action":"sensitive.action","params":{"text":"sensitive data"}}
        })).await;
        let ack = read(&mut socket).await;
        assert_eq!(ack["id"], 13);
        assert_eq!(ack["result"]["invocation"], "inv");
        for phase in ["accepted", "running", "failed"] {
            let event = read(&mut socket).await;
            assert_eq!(event["method"], "action.lifecycle");
            assert_eq!(event["params"]["invocation"], "inv");
            assert_eq!(event["params"]["phase"]["type"], phase);
            assert!(!event.to_string().contains("sensitive"));
        }
        child.start_kill().unwrap();
        let output = child.wait_with_output().await.unwrap();
        assert!(!String::from_utf8_lossy(&output.stderr).contains(TOKEN));
    }).await.unwrap();
}
