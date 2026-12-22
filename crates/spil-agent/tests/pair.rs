#![allow(clippy::unwrap_used)]

use std::{path::Path, process::Stdio, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use spil_pki::HubIdentity;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    process::{Child, Command},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
    },
};

const TOKEN: &str = "0123456789abcdef0123456789ABCDEF";
const PIN: &str = "001928";

fn agent(command: &str, data: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_spil-agent"));
    cmd.args([command, "--machine", "desk", "--data-dir"])
        .arg(data)
        .env("SPIL_AGENT_TOKEN", TOKEN)
        .kill_on_drop(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

async fn pair(data: &Path, hub: &str, fp: &str, pin: &str) -> Child {
    let mut child = agent("pair", data)
        .args(["--hub", hub, "--fingerprint", fp])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{pin}\r\n").as_bytes())
        .await
        .unwrap();
    child
}

#[tokio::test]
async fn missing_credentials_never_fall_back_to_local_authentication() {
    let data = tempfile::tempdir().unwrap();
    let output = timeout(
        Duration::from_secs(5),
        agent("run", data.path()).arg("--paired").output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("credentials"));
}

#[tokio::test]
async fn invalid_pin_is_rejected_before_connecting_and_never_printed() {
    let data = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = listener.local_addr().unwrap().to_string();
    for bad in [
        "12345",
        "1234567",
        "a23456",
        "123456 ",
        "１２３４５６",
        "1２３４５６",
    ] {
        let child = pair(data.path(), &hub, &"a".repeat(64), bad).await;
        let output = timeout(Duration::from_secs(5), child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("six ASCII digits"), "{error}");
        assert!(!error.contains(bad));
    }
    assert!(
        timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn pairing_starts_with_tls_and_plaintext_failure_leaves_no_identity() {
    let data = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = format!("localhost:{}", listener.local_addr().unwrap().port());
    let child = pair(data.path(), &hub, &"a".repeat(64), PIN).await;
    let connected = timeout(Duration::from_secs(5), listener.accept()).await;
    assert!(connected.is_ok(), "pair did not connect");
    let (mut tcp, _) = connected.unwrap().unwrap();
    assert_eq!(tcp.read_u8().await.unwrap(), 22);
    tcp.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
    drop(tcp);
    let output = timeout(Duration::from_secs(5), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!error.contains(PIN) && !error.contains(TOKEN));
    assert_eq!(std::fs::read_dir(data.path()).unwrap().count(), 0);
    assert!(
        timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err()
    );
}

type Tls = TlsStream<tokio::net::TcpStream>;
type Socket = WebSocketStream<Tls>;

async fn upgrade(tls: Tls, path: &str) -> Socket {
    accept_hdr_async(tls, |request: &Request, response: Response| {
        assert_eq!(request.uri().path(), path);
        Ok(response)
    })
    .await
    .unwrap()
}

async fn send(socket: &mut Socket, value: impl Serialize) {
    socket
        .send(Message::text(serde_json::to_string(&value).unwrap()))
        .await
        .unwrap();
}

async fn receive<T: DeserializeOwned>(socket: &mut Socket) -> T {
    let frame = socket.next().await.unwrap().unwrap();
    serde_json::from_str(frame.to_text().unwrap()).unwrap()
}

async fn asset_request(
    listener: &TcpListener,
    acceptor: &TlsAcceptor,
    cert: &[u8],
) -> (Tls, String) {
    let connected = timeout(Duration::from_secs(3), listener.accept()).await;
    assert!(connected.is_ok(), "missing paired asset prefetch");
    let mut tls = acceptor
        .accept(connected.unwrap().unwrap().0)
        .await
        .unwrap();
    assert_eq!(
        tls.get_ref().1.peer_certificates().unwrap()[0].as_ref(),
        cert
    );
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        request.push(tls.read_u8().await.unwrap());
    }
    let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
    let address = listener.local_addr().unwrap();
    assert!(request.contains(&format!("\r\nhost: {address}\r\n")));
    (tls, request)
}

async fn prefetch(
    listener: &TcpListener,
    acceptor: &TlsAcceptor,
    cert: &[u8],
    socket: &mut Socket,
) {
    // Prefetch is independent of audio output support, including on the macOS stub.
    let mut sounds =
        [vec![1; 24_044], vec![2; 1_644]].map(|data| (spil_pki::fingerprint(&data), data));
    let hashes = sounds.each_ref().map(|(hex, _)| format!("sha256:{hex}"));
    let body = serde_json::to_string(&hashes).unwrap();
    let (mut tls, request) = asset_request(listener, acceptor, cert).await;
    assert!(request.starts_with("get /api/agent/assets http/1.1\r\n"));
    let reply = format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    tls.write_all(reply.as_bytes()).await.unwrap();
    tls.shutdown().await.unwrap();
    for _ in 0..sounds.len() {
        let (mut tls, request) = asset_request(listener, acceptor, cert).await;
        assert!(request.contains("\r\nrange: bytes=0-"));
        let (hex, bytes) = sounds
            .iter_mut()
            .find(|(hex, _)| request.starts_with(&format!("get /assets/sha256/{hex} http/1.1\r\n")))
            .unwrap();
        assert!(!bytes.is_empty(), "duplicate prefetch: {hex}");
        let len = bytes.len();
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\nConnection: close\r\nContent-Length: {len}\r\nContent-Range: bytes 0-{}/{len}\r\n\r\n",
            len - 1
        );
        tls.write_all(head.as_bytes()).await.unwrap();
        tls.write_all(bytes).await.unwrap();
        tls.shutdown().await.unwrap();
        bytes.clear();
    }
    let reported = timeout(Duration::from_secs(3), async {
        loop {
            let delta = receive::<Value>(socket).await;
            if delta["params"]["changes"]["cache_bytes"]["value"] == 25_688 {
                break;
            }
        }
    })
    .await;
    assert!(
        reported.is_ok(),
        "missing combined tone and pad cache statistic"
    );
}

#[tokio::test]
async fn pair_then_reconnect_uses_the_granted_certificate_and_pinned_hub() {
    let data = tempfile::tempdir().unwrap();
    let hub = HubIdentity::open(&data.path().join("hub"), &[], None).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let fp = hub.fingerprint();
    let child = pair(data.path(), &address, &fp, PIN).await;
    timeout(Duration::from_secs(15), async {
        let connected = timeout(Duration::from_secs(5), listener.accept()).await;
        assert!(connected.is_ok(), "pair did not connect");
        let acceptor = TlsAcceptor::from(std::sync::Arc::new(hub.server_config().unwrap()));
        let tls = acceptor
            .accept(connected.unwrap().unwrap().0)
            .await
            .unwrap();
        assert!(tls.get_ref().1.peer_certificates().is_none());
        let exporter = tls
            .get_ref()
            .1
            .export_keying_material([0; 32], b"EXPORTER-Spil-Pair-v1", None)
            .unwrap();
        let mut socket = upgrade(tls, "/pair").await;
        let (server, challenge) =
            spil_pair::Server::start(PIN, "desk", &fp, &exporter, receive(&mut socket).await)
                .unwrap();
        send(&mut socket, challenge).await;
        let verified = server.verify(receive(&mut socket).await).unwrap();
        let cert = hub.issue("desk", verified.csr()).unwrap();
        send(&mut socket, verified.issue(cert.clone()).unwrap()).await;
        let output = child.wait_with_output().await.unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{error}");
        assert!(!error.contains(PIN) && !String::from_utf8_lossy(&output.stdout).contains(PIN));

        let mut agent = agent("run", data.path()).arg("--paired").spawn().unwrap();
        let other = HubIdentity::open(&data.path().join("other"), &[], None).unwrap();
        let wrong = TlsAcceptor::from(std::sync::Arc::new(other.server_config().unwrap()));
        assert!(
            wrong
                .accept(listener.accept().await.unwrap().0)
                .await
                .is_err()
        );
        let tls = acceptor
            .accept(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        assert_eq!(
            tls.get_ref().1.peer_certificates().unwrap()[0].as_ref(),
            cert
        );
        let mut socket = upgrade(tls, "/agent").await;
        let hello: Value = receive(&mut socket).await;
        assert_eq!(hello["params"]["kind"], "desk");
        assert_eq!(
            hello["params"]["credential"],
            json!({"type":"client_certificate"})
        );
        assert!(!hello.to_string().contains(TOKEN));
        send(
            &mut socket,
            json!({"jsonrpc":"2.0","id":hello["id"],"result":{
                "node_id":"desk","scopes":["agent"],"negotiated_version":1,
                "hub_id":"test","hub_version":"1"
            }}),
        )
        .await;
        send(
            &mut socket,
            json!({"jsonrpc":"2.0","id":2,"method":"state.snapshot","params":{"stream":"desk"}}),
        )
        .await;
        assert_eq!(
            receive::<Value>(&mut socket).await["result"]["stream"],
            "desk"
        );
        prefetch(&listener, &acceptor, &cert, &mut socket).await;
        agent.kill().await.unwrap();
    })
    .await
    .unwrap();
}
