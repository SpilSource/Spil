use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_agent_core::Agent;
use spil_pki::{AgentKey, HubIdentity};
use spil_platform::fakes::FakePlatform;
use spil_protocol::AssetHash;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

use super::super::{Connection, Credentials, run};

type Socket = WebSocketStream<TlsStream<TcpStream>>;

async fn recv(socket: &mut Socket) -> Value {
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

struct TestHub {
    listener: TcpListener,
    acceptor: TlsAcceptor,
    cert: Vec<u8>,
}

impl TestHub {
    async fn tls(&self) -> TlsStream<TcpStream> {
        let socket = self.listener.accept().await.unwrap().0;
        let tls = self.acceptor.accept(socket).await.unwrap();
        assert_eq!(
            tls.get_ref().1.peer_certificates().unwrap()[0].as_ref(),
            self.cert
        );
        tls
    }
    async fn reply(&self, path: &str, range: Option<(usize, usize)>, headers: &str, body: &[u8]) {
        let mut tls = self.tls().await;
        let mut data = Vec::new();
        while !data.ends_with(b"\r\n\r\n") {
            data.push(tls.read_u8().await.unwrap());
        }
        let request = String::from_utf8(data).unwrap().to_ascii_lowercase();
        assert!(request.starts_with(&format!("get {path} http/1.1\r\n")));
        let status = if let Some((start, end)) = range {
            assert!(
                request.contains(&format!("\r\nrange: bytes={start}-{end}\r\n")),
                "{request}"
            );
            "206 Partial Content"
        } else {
            "200 OK"
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",
            body.len()
        );
        tls.write_all(&[head.as_bytes(), body].concat())
            .await
            .unwrap();
        tls.shutdown().await.unwrap();
    }
}

async fn play(socket: &mut Socket, id: &str, hash: AssetHash) {
    send(
        socket,
        json!({
            "jsonrpc":"2.0","id":id,"method":"action.invoke",
            "params":{"invocation":id,"action":"audio.play",
                "params":{"sound":{"asset":hash},"route":"mic","mic":0.5}}
        }),
    )
    .await;
    assert_eq!(recv(socket).await["result"]["invocation"], id);
    for phase in ["accepted", "running"] {
        assert_eq!(recv(socket).await["params"]["phase"]["type"], phase);
    }
}

fn hash(bytes: &[u8]) -> AssetHash {
    format!("sha256:{}", spil_pki::fingerprint(bytes))
        .parse()
        .unwrap()
}

#[tokio::test]
async fn paired_prefetch_and_unlisted_live_ranges_are_verified_before_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let identity = HubIdentity::open(&dir.path().join("hub"), &[], None).unwrap();
    let key = AgentKey::generate().unwrap();
    let hub = TestHub {
        listener: TcpListener::bind("127.0.0.1:0").await.unwrap(),
        acceptor: TlsAcceptor::from(Arc::new(identity.server_config().unwrap())),
        cert: identity.issue("pc", &key.csr().unwrap()).unwrap(),
    };
    let credentials = Credentials {
        machine: "pc".into(),
        hub: hub.listener.local_addr().unwrap().to_string(),
        fingerprint: identity.fingerprint(),
        key: key.to_der(),
        cert: hub.cert.clone(),
    };
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    let connection = Connection::paired(credentials, dir.path()).unwrap();
    let task = tokio::spawn(run(agent, connection, "pc".into(), None));
    timeout(Duration::from_secs(8), async {
        let mut socket = accept_async(hub.tls().await).await.unwrap();
        let hello = recv(&mut socket).await;
        let actions = hello["params"]["capabilities"]["actions"]
            .as_array()
            .unwrap();
        assert!(actions.iter().any(|a| a["id"] == "audio.play"));
        send(
            &mut socket,
            json!({"jsonrpc":"2.0","id":hello["id"],"result":{
                "node_id":"pc","scopes":["agent"],"negotiated_version":1,
                "hub_id":"test","hub_version":"1"
            }}),
        )
        .await;
        assert_cache(&mut socket, 0).await;
        let stored = hash(b"bell");
        let manifest = serde_json::to_vec(&[stored]).unwrap();
        hub.reply("/api/agent/assets", None, "", &manifest).await;
        hub.reply(
            &path(stored),
            FIRST,
            "Content-Range: bytes 0-3/4\r\n",
            b"bell",
        )
        .await;
        let delta = socket.next().await.unwrap().unwrap();
        let delta: Value = serde_json::from_str(delta.to_text().unwrap()).unwrap();
        assert_eq!(delta["params"]["changes"]["cache_bytes"]["value"], 4);
        play(&mut socket, "cached", stored).await;
        assert_eq!(recv(&mut socket).await["params"]["phase"]["type"], "done");
        invalid_ranges(&hub, &mut socket).await;
        live_ranges(&hub, &mut socket).await;
        assert_cache(&mut socket, 4).await;
        let played = fake.audio_out.routed();
        assert_eq!(played.len(), 3);
        assert_eq!(played[0].bytes, b"bell");
        assert_eq!(played[1].bytes, b"live");
        assert_eq!((played[1].monitor, played[1].mic), (0.0, 0.5));
        assert_eq!(played[2].bytes, vec![23; 262145]);
        assert!(fake.tray.select("quit"));
        task.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}

const FIRST: Option<(usize, usize)> = Some((0, 262143));

fn path(hash: AssetHash) -> String {
    format!("/assets/sha256/{}", hash.hex())
}

async fn assert_cache(socket: &mut Socket, size: usize) {
    send(socket, super::snapshot()).await;
    let response = recv(socket).await;
    assert_eq!(response["result"]["entries"]["cache_bytes"]["value"], size);
}

async fn invalid_ranges(hub: &TestHub, socket: &mut Socket) {
    let sound = hash(b"test");
    for (id, range, headers) in [
        ("not-partial", None, "Content-Range: bytes 0-3/4\r\n"),
        ("missing", FIRST, ""),
        ("shifted", FIRST, "Content-Range: bytes 1-4/5\r\n"),
        (
            "oversize",
            FIRST,
            "Content-Range: bytes 0-262143/10485761\r\n",
        ),
        ("short", FIRST, "Content-Range: bytes 0-4/5\r\n"),
        ("excess", FIRST, "Content-Range: bytes 0-2/3\r\n"),
        (
            "ambiguous",
            FIRST,
            "Content-Range: bytes 0-3/4\r\nContent-Range: bytes 1-4/5\r\n",
        ),
    ] {
        play(socket, id, sound).await;
        hub.reply(&path(sound), range, headers, b"test").await;
        assert_eq!(
            recv(socket).await["params"]["phase"]["type"],
            "failed",
            "{id}"
        );
    }
}

async fn live_ranges(hub: &TestHub, socket: &mut Socket) {
    let live = hash(b"live");
    for (id, body, phase) in [("bad", b"evil", "failed"), ("ok", b"live", "done")] {
        play(socket, id, live).await;
        hub.reply(
            &path(live),
            FIRST,
            "Content-Range: bytes 0-3/4\r\nCache-Control: private, No-Store\r\n",
            body,
        )
        .await;
        assert_eq!(recv(socket).await["params"]["phase"]["type"], phase);
    }
    let bytes = vec![23; 262145];
    let sound = hash(&bytes);
    play(socket, "split", sound).await;
    hub.reply(
        &path(sound),
        FIRST,
        "Content-Range: bytes 0-262143/262145\r\nCache-Control: no-store\r\n",
        &bytes[..262144],
    )
    .await;
    hub.reply(
        &path(sound),
        Some((262144, 262144)),
        "Content-Range: bytes 262144-262144/262145\r\n",
        &bytes[262144..],
    )
    .await;
    assert_eq!(recv(socket).await["params"]["phase"]["type"], "done");
}
