#![allow(clippy::unwrap_used)]

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_connector_sdk::{ChannelConnector, Client, ClientError};
use spil_protocol::{
    ActionDecl, ActionPhase, Capabilities, CatalogInfo, ConnectorEvent, Credential, EventDecl,
    Request, Role, SecretString, SideEffect, StateKeyDecl, StateType, StateValue,
    jsonrpc::code,
    methods::{self, SessionHello},
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{broadcast, mpsc, watch},
    time::timeout,
};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

const TOKEN: &str = "SecretTokenExpectedOnlyInTheHello123";
const LOCAL: &str = "ws://127.0.0.1:7420/connector";
type Socket = WebSocketStream<TcpStream>;

fn client(url: &str) -> Client {
    Client::new(url, None, SecretString::new(TOKEN)).unwrap()
}

#[test]
fn requires_strong_local_token_and_exact_transport() {
    for bad in ["", "short", "12345678901234567890123456789012!"] {
        assert!(matches!(
            Client::new(LOCAL, None, SecretString::new(bad)),
            Err(ClientError::Token)
        ));
    }
    let pin = "f".repeat(64);
    for (url, fingerprint) in [
        ("ws://localhost:7420/connector", None),
        ("ws://192.0.2.1/connector", None),
        ("ws://127.0.0.1/ws", None),
        ("ws://a:b@127.0.0.1/connector", None),
        ("ws://127.0.0.1/connector?token=unsafe", None),
        ("wss://spil.local/connector", None),
        ("wss://spil.local/connector", Some("bad")),
        (LOCAL, Some(pin.as_str())),
    ] {
        assert!(
            Client::new(url, fingerprint, SecretString::new(TOKEN)).is_err(),
            "{url}"
        );
    }
    assert!(!format!("{:?}", client(LOCAL)).contains(TOKEN));
    client("ws://[::1]:7420/connector");
}

fn declarations() -> Capabilities {
    Capabilities {
        actions: vec![ActionDecl {
            id: "increment".into(),
            title: "Increment".into(),
            description: None,
            params_schema: json!({"type":"object"}),
            side_effect: SideEffect::Local,
        }],
        state: vec![StateKeyDecl {
            key: "count".into(),
            title: None,
            ty: StateType::Number {
                min: None,
                max: None,
                unit: None,
            },
        }],
        events: vec![EventDecl {
            id: "changed".into(),
            title: None,
            payload_schema: json!({}),
        }],
        catalog: Some(CatalogInfo {
            searchable: true,
            total: Some(2),
        }),
        ..Capabilities::default()
    }
}

async fn recv(ws: &mut Socket) -> Value {
    let text = ws.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(!text.contains(TOKEN));
    serde_json::from_str(&text).unwrap()
}

async fn rpc(ws: &mut Socket, method: &str, params: Value) -> Value {
    let req = json!({"jsonrpc":"2.0", "id":"req", "method":method, "params":params});
    ws.send(Message::text(req.to_string())).await.unwrap();
    let reply = recv(ws).await;
    assert_eq!(reply["id"], "req", "{reply}");
    reply
}

async fn welcome(listener: &TcpListener) -> Socket {
    let mut ws = accept_async(listener.accept().await.unwrap().0)
        .await
        .unwrap();
    let hello: Request =
        serde_json::from_str(&ws.next().await.unwrap().unwrap().into_text().unwrap()).unwrap();
    assert_eq!(hello.method, "session.hello");
    let params = methods::request_params::<SessionHello>(&hello).unwrap();
    assert_eq!(params.role, Role::Connector);
    assert_eq!(params.kind, "counter");
    assert_eq!(params.capabilities, declarations());
    assert_eq!(
        params.credential,
        Some(Credential::Bearer {
            token: SecretString::new(TOKEN)
        })
    );
    let reply = json!({"jsonrpc":"2.0","id":hello.id,"result":{
        "negotiated_version":1,"node_id":"counter","scopes":[],"hub_id":"fake","hub_version":"1"
    }});
    ws.send(Message::text(reply.to_string())).await.unwrap();
    ws
}

async fn phase(ws: &mut Socket, expected: &str) {
    let event = recv(ws).await;
    assert_eq!(event["method"], "action.lifecycle");
    assert_eq!(event["params"]["invocation"], "i");
    assert_eq!(event["params"]["phase"]["type"], expected);
}

fn count(value: u32) -> Arc<BTreeMap<String, StateValue>> {
    Arc::new(BTreeMap::from([(
        "count".into(),
        StateValue::Known(json!(value)),
    )]))
}

#[tokio::test]
async fn loopback_stream_resync_actions_events_and_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = client(&format!(
        "ws://{}/connector",
        listener.local_addr().unwrap()
    ));
    let (actions, mut calls) = mpsc::channel(1);
    let (updates, state) = watch::channel(Some(count(0)));
    let (events, _) = broadcast::channel(2);
    let connector = ChannelConnector::new("counter", declarations(), actions, state)
        .with_events(events.clone());
    let task = tokio::spawn(async move { client.run(&connector).await });
    let result = timeout(Duration::from_secs(5), async {
        let mut ws = welcome(&listener).await;
        let invoke = json!({"invocation":"i","action":"increment","params":{}});
        let stream = json!({"stream":"counter"});
        let before = rpc(&mut ws, "action.invoke", invoke.clone()).await;
        assert_eq!(before["error"]["code"], code::HANDSHAKE_REQUIRED);
        let wrong = rpc(&mut ws, "state.snapshot", json!({"stream":"other"})).await;
        assert_eq!(wrong["error"]["code"], code::INVALID_PARAMS);
        let snapshot = rpc(&mut ws, "state.snapshot", stream.clone()).await;
        assert_eq!(
            snapshot["result"],
            json!({"stream":"counter","seq":0,"entries":count(0).as_ref()})
        );
        updates.send(Some(count(0))).unwrap();
        updates.send(Some(count(1))).unwrap();
        let delta = recv(&mut ws).await;
        assert_eq!(delta["method"], "state.delta");
        assert_eq!(
            delta["params"],
            json!({"stream":"counter","seq":1,"changes":count(1).as_ref()})
        );
        updates.send(None).unwrap();
        let offline = recv(&mut ws).await;
        assert_eq!(offline["params"]["seq"], 2);
        assert_eq!(offline["params"]["changes"]["count"]["status"], "unknown");
        updates.send(Some(count(2))).unwrap();
        assert_eq!(recv(&mut ws).await["params"]["seq"], 3);
        let snapshot = rpc(&mut ws, "state.snapshot", stream.clone()).await;
        assert_eq!(
            snapshot["result"],
            json!({"stream":"counter","seq":3,"entries":count(2).as_ref()})
        );
        let query = json!({"kind":"actions","query":"INC","limit":1});
        let page = rpc(&mut ws, "catalog.search", query).await;
        assert_eq!(page["result"]["actions"][0]["id"], "increment");
        let ack = rpc(&mut ws, "action.invoke", invoke.clone()).await;
        assert_eq!(ack["result"], json!({"invocation":"i"}));
        phase(&mut ws, "accepted").await;
        phase(&mut ws, "running").await;
        let (call, reply) = calls.recv().await.unwrap();
        assert_eq!(call.action, "increment");
        events
            .send(ConnectorEvent {
                event: "changed".into(),
                payload: json!(2),
            })
            .unwrap();
        assert_eq!(recv(&mut ws).await["method"], "event.emit");
        reply
            .send(ActionPhase::Failed {
                reason: TOKEN.into(),
            })
            .unwrap();
        phase(&mut ws, "failed").await;
        drop(ws);
        updates.send(Some(count(4))).unwrap();
        let mut ws = welcome(&listener).await;
        let fresh = rpc(&mut ws, "state.snapshot", stream).await;
        assert_eq!(
            fresh["result"],
            json!({"stream":"counter","seq":0,"entries":count(4).as_ref()})
        );
        let duplicate = rpc(&mut ws, "action.invoke", invoke).await;
        assert_eq!(duplicate["error"]["code"], code::INVALID_REQUEST);
        assert!(calls.try_recv().is_err());
    })
    .await;
    task.abort();
    assert!(
        result.is_ok(),
        "fake did not complete the connector exchange"
    );
}

#[tokio::test]
async fn tls_pin_verified_before_hello_and_rejection_redacted() {
    let dir = tempfile::tempdir().unwrap();
    let identity = spil_pki::HubIdentity::open(dir.path(), &[], None).unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(identity.server_config().unwrap()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("wss://{}/connector", listener.local_addr().unwrap());
    let (actions, _calls) = mpsc::channel(1);
    let (_tx, state) = watch::channel(Some(count(0)));
    let connector = ChannelConnector::new("counter", declarations(), actions, state);
    for good in [false, true] {
        let pin = if good {
            identity.fingerprint()
        } else {
            "0".repeat(64)
        };
        let client = Client::new(&url, Some(&pin), SecretString::new(TOKEN)).unwrap();
        let fake = async {
            let tls = acceptor.accept(listener.accept().await.unwrap().0).await;
            assert_eq!(tls.is_ok(), good);
            if let Ok(tls) = tls {
                let mut ws = accept_async(tls).await.unwrap();
                let hello: Request =
                    serde_json::from_str(&ws.next().await.unwrap().unwrap().into_text().unwrap())
                        .unwrap();
                let error =
                    json!({"jsonrpc":"2.0","id":hello.id,"error":{"code":-32002,"message":TOKEN}});
                ws.send(Message::text(error.to_string())).await.unwrap();
            }
        };
        let exchange = timeout(Duration::from_secs(4), async {
            tokio::join!(client.run(&connector), fake)
        })
        .await;
        assert!(exchange.is_ok(), "fake did not complete TLS exchange");
        let (result, ()) = exchange.unwrap();
        let error = result.unwrap_err();
        assert!(!format!("{error:?} {error}").contains(TOKEN));
        assert_eq!(
            error,
            if good {
                ClientError::Rejected
            } else {
                ClientError::Tls
            }
        );
    }
}
