use std::{
    sync::{Mutex, mpsc},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_platform::{Media, PlatformError, TrayStatus, Volume, fakes::FakePlatform};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

use super::{Agent, Arc, Connection, MAX_ACTIONS, SecretString, run};

mod audio;

type Socket = WebSocketStream<TcpStream>;

async fn recv(socket: &mut Socket) -> Value {
    let frame = socket.next().await.unwrap().unwrap();
    serde_json::from_str(frame.to_text().unwrap()).unwrap()
}

async fn send(socket: &mut Socket, msg: Value) {
    socket.send(Message::text(msg.to_string())).await.unwrap();
}

fn snapshot() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"state.snapshot","params":{"stream":"pc"}})
}

async fn subscribe(listener: &TcpListener, fake: &FakePlatform) -> (Socket, Value) {
    let client = timeout(Duration::from_secs(2), listener.accept()).await;
    assert!(client.is_ok(), "agent did not connect");
    let mut socket = accept_async(client.unwrap().unwrap().0).await.unwrap();
    let hello = recv(&mut socket).await;
    assert!(
        !hello["params"]["capabilities"]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == "audio.play")
    );
    assert_eq!(fake.tray.status(), Some(TrayStatus::Offline));
    send(
        &mut socket,
        json!({
            "jsonrpc":"2.0","id":hello["id"],"result":{
                "node_id":"pc","scopes":["agent"],"negotiated_version":1,
                "hub_id":"test","hub_version":"1"
            }
        }),
    )
    .await;
    send(&mut socket, snapshot()).await;
    let initial = recv(&mut socket).await;
    assert_eq!(fake.tray.status(), Some(TrayStatus::Connected));
    assert_eq!(initial["result"]["entries"]["muted"]["value"], false);
    (socket, initial)
}

async fn invoke(socket: &mut Socket, invocation: &str) {
    send(
        socket,
        json!({
            "jsonrpc":"2.0","id":invocation,"method":"action.invoke",
            "params":{"invocation":invocation,"action":"media.next","params":{}}
        }),
    )
    .await;
    assert_eq!(recv(socket).await["result"]["invocation"], invocation);
    assert_eq!(recv(socket).await["params"]["phase"]["type"], "accepted");
}

#[tokio::test]
async fn offline_obs_rejection_reserves_the_invocation_across_connectors() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let obs = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let task = tokio::spawn(run(
        agent,
        Connection::Local(
            listener.local_addr().unwrap(),
            SecretString::new("x".repeat(32)),
        ),
        "pc".into(),
        Some(obs.local_addr().unwrap()),
    ));
    timeout(Duration::from_secs(5), async {
        let (mut socket, initial) = subscribe(&listener, &fake).await;
        assert_eq!(initial["result"]["entries"]["obs.online"]["value"], false);
        for action in ["obs.stream.start", "media.next"] {
            send(
                &mut socket,
                json!({"jsonrpc":"2.0","id":action,"method":"action.invoke",
                "params":{"invocation":"same","action":action,"params":{}}}),
            )
            .await;
            assert_eq!(recv(&mut socket).await["result"]["invocation"], "same");
            assert_eq!(
                recv(&mut socket).await["params"]["phase"]["type"],
                "accepted"
            );
            assert_eq!(
                recv(&mut socket).await["params"]["phase"]["type"],
                "running"
            );
            assert_eq!(recv(&mut socket).await["params"]["phase"]["type"], "failed");
        }
    })
    .await
    .unwrap();
    task.abort();
}

#[tokio::test]
async fn streams_changes_executes_once_and_quits_from_the_tray() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let agent = Agent::new(fake.platform(), "linux", dir.path().into(), false, false).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let task = tokio::spawn(run(
        agent,
        Connection::Local(
            listener.local_addr().unwrap(),
            SecretString::new("x".repeat(32)),
        ),
        "pc".into(),
        None,
    ));
    timeout(Duration::from_secs(8), async {
        let (mut socket, initial) = subscribe(&listener, &fake).await;
        let seq = initial["result"]["seq"].as_u64().unwrap();
        assert!(
            timeout(Duration::from_millis(650), socket.next())
                .await
                .is_err()
        );
        fake.volume.set_muted(true).unwrap();
        let delta = recv(&mut socket).await;
        assert_eq!(delta["method"], "state.delta");
        assert_eq!(
            delta["params"],
            json!({
                "stream":"pc","seq":seq+1,"changes":{"muted":{"status":"known","value":true}}
            })
        );
        send(&mut socket, snapshot()).await;
        let resync = recv(&mut socket).await;
        assert_eq!(resync["result"]["seq"], seq + 1);
        assert_eq!(resync["result"]["entries"]["muted"]["value"], true);
        fake.volume.set_volume(0.25).unwrap();
        let next = recv(&mut socket).await;
        assert_eq!(next["params"]["seq"], seq + 2);
        assert_eq!(next["params"]["changes"]["volume"]["value"], 0.25);
        for terminal in ["done", "failed"] {
            invoke(&mut socket, "same").await;
            for phase in ["running", terminal] {
                assert_eq!(recv(&mut socket).await["params"]["phase"]["type"], phase);
            }
        }
        assert_eq!(fake.media.actions().len(), 1);
        assert!(fake.tray.select("quit"));
        assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
        task.await.unwrap().unwrap();
        assert_eq!(fake.tray.status(), Some(TrayStatus::Offline));
    })
    .await
    .unwrap();
}

struct SlowMedia(Mutex<mpsc::Receiver<()>>);

impl Media for SlowMedia {
    fn next(&self) -> Result<(), PlatformError> {
        let _ = self.0.lock().unwrap().recv_timeout(Duration::from_secs(5));
        Ok(())
    }

    fn play_pause(&self) -> Result<(), PlatformError> {
        unreachable!()
    }
    fn previous(&self) -> Result<(), PlatformError> {
        unreachable!()
    }
    fn stop(&self) -> Result<(), PlatformError> {
        unreachable!()
    }
}

#[tokio::test]
async fn blocked_actions_stay_bounded_across_disconnect_and_do_not_block_quit() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakePlatform::new(dir.path());
    let (release, gate) = mpsc::channel();
    let platform = fake
        .platform()
        .with_media(Arc::new(SlowMedia(Mutex::new(gate))));
    let agent = Agent::new(platform, "linux", dir.path().into(), false, false).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let task = tokio::spawn(run(
        agent,
        Connection::Local(
            listener.local_addr().unwrap(),
            SecretString::new("x".repeat(32)),
        ),
        "pc".into(),
        None,
    ));
    timeout(Duration::from_secs(4), async {
        let (mut socket, _) = subscribe(&listener, &fake).await;
        for id in 0..MAX_ACTIONS {
            invoke(&mut socket, &id.to_string()).await;
            assert_eq!(
                recv(&mut socket).await["params"]["phase"]["type"],
                "running"
            );
        }
        send(&mut socket, snapshot()).await;
        assert_eq!(recv(&mut socket).await["result"]["stream"], "pc");
        drop(socket);
        let (mut socket, _) = subscribe(&listener, &fake).await;
        invoke(&mut socket, "overflow").await;
        let phase = recv(&mut socket).await;
        assert_eq!(phase["params"]["phase"]["type"], "failed");
        assert_eq!(phase["params"]["phase"]["reason"], "agent busy");
        drop(socket);
        while fake.tray.status() != Some(TrayStatus::Offline) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(fake.tray.select("quit"));
        task.await.unwrap().unwrap();
    })
    .await
    .unwrap();
    drop(release);
}
