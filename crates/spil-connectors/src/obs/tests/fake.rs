use std::{collections::BTreeMap, sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_protocol::{ActionInvoke, ActionPhase, SecretString, StateValue};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

type Snapshot = Arc<BTreeMap<String, StateValue>>;

pub(super) struct Harness {
    server: TcpListener,
    requests: mpsc::Sender<(ActionInvoke, oneshot::Sender<ActionPhase>)>,
    state: watch::Receiver<Option<Snapshot>>,
    task: JoinHandle<()>,
    counter: u32,
}

pub(super) async fn within<T>(work: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(3), work)
        .await
        .expect("OBS exchange timed out")
}

impl Harness {
    pub(super) async fn new(password: Option<&str>) -> Self {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (requests, rx) = mpsc::channel(8);
        let (tx, state) = watch::channel(None);
        let task = tokio::spawn(super::super::run(
            server.local_addr().unwrap(),
            password.map(SecretString::new),
            rx,
            tx,
        ));
        Self {
            server,
            requests,
            state,
            task,
            counter: 0,
        }
    }

    pub(super) async fn accept(&self) -> Obs {
        let (socket, addr) = within(self.server.accept()).await.unwrap();
        assert!(addr.ip().is_loopback());
        Obs(within(accept_async(socket)).await.unwrap())
    }

    pub(super) async fn invoke(
        &mut self,
        action: &str,
        params: Value,
    ) -> oneshot::Receiver<ActionPhase> {
        self.counter += 1;
        let invoke = ActionInvoke {
            invocation: self.counter.to_string().into(),
            action: action.to_owned(),
            params,
        };
        let (tx, rx) = oneshot::channel();
        within(self.requests.send((invoke, tx))).await.unwrap();
        rx
    }

    pub(super) async fn snapshot(&mut self) -> Snapshot {
        within(self.state.wait_for(Option::is_some))
            .await
            .unwrap()
            .clone()
            .unwrap()
    }

    pub(super) async fn changed(&mut self) -> Option<Snapshot> {
        within(self.state.changed()).await.unwrap();
        self.state.borrow_and_update().clone()
    }

    pub(super) async fn stop(mut self) {
        drop(self.requests);
        within(self.task).await.unwrap();
        assert!(self.state.borrow_and_update().is_none());
    }
}

pub(super) struct Obs(WebSocketStream<TcpStream>);

impl Obs {
    async fn send(&mut self, value: Value) {
        within(self.0.send(Message::Text(value.to_string().into())))
            .await
            .unwrap();
    }

    async fn read(&mut self, op: u8) -> Value {
        let frame = within(self.0.next()).await.unwrap().unwrap();
        let mut msg: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
        assert_eq!(msg["op"], op);
        msg["d"].take()
    }

    pub(super) async fn hello(&mut self, auth: bool) {
        let mut hello = json!({"op":0, "d":{"rpcVersion":1, "obsWebSocketVersion":"5.6.0"}});
        if auth {
            hello["d"]["authentication"] = json!({"challenge":"nonce", "salt":"seed"});
        }
        self.send(hello).await;
        let identify = self.read(1).await;
        assert_eq!(identify["rpcVersion"], 1);
        assert_eq!(identify["eventSubscriptions"].as_u64().unwrap() & 78, 78);
        if auth {
            assert_eq!(
                identify["authentication"],
                "l67U9uEJwXstIANCJfm3iw55Tm+6yNJ3yqNWIw39Uc4="
            );
        } else {
            assert!(identify.get("authentication").is_none());
        }
        self.send(json!({"op":2, "d":{"negotiatedRpcVersion":1}}))
            .await;
    }

    pub(super) async fn require_password(&mut self) {
        self.send(json!({"op":0, "d":{"rpcVersion":1,
            "authentication":{"challenge":"nonce", "salt":"seed"}
        }}))
        .await;
        assert!(matches!(
            within(self.0.next()).await,
            None | Some(Err(_) | Ok(Message::Close(_)))
        ));
    }

    pub(super) async fn request(&mut self, method: &str, data: Value) -> Value {
        let request = self.read(6).await;
        assert_eq!(request["requestType"], method);
        assert_eq!(request["requestData"], data);
        assert!(request["requestId"].is_string());
        request
    }

    pub(super) async fn reply(&mut self, req: &Value, code: u16, data: Value) {
        let mut frame = json!({"op":7,"d":{
            "requestType":req["requestType"], "requestId":req["requestId"],
            "requestStatus":{"result":code==100, "code":code, "comment":"private OBS diagnostic"},
        }});
        if data != json!({}) {
            frame["d"]["responseData"] = data;
        }
        self.send(frame).await;
    }

    pub(super) async fn exchange(&mut self, method: &str, params: Value, result: Value) {
        let req = self.request(method, params).await;
        self.reply(&req, 100, result).await;
    }

    pub(super) async fn event(&mut self, kind: &str, intent: u8, data: Value) {
        self.send(json!({"op":5,"d":{"eventType":kind,"eventIntent":intent,"eventData":data}}))
            .await;
    }

    pub(super) async fn snapshot(&mut self, mic: bool) {
        self.exchange("GetSceneList", json!({}), json!({
            "currentProgramSceneName":"Intro",
            "scenes":[{"sceneName":"Intro","sceneIndex":0},{"sceneName":"Camera","sceneIndex":1}]
        })).await;
        self.exchange("GetStreamStatus", json!({}), json!({"outputActive":false}))
            .await;
        self.exchange("GetRecordStatus", json!({}), json!({"outputActive":true}))
            .await;
        let inputs = if mic {
            json!({"mic1":"Studio mic"})
        } else {
            json!({"mic1":null})
        };
        self.exchange("GetSpecialInputs", json!({}), inputs).await;
        if mic {
            self.exchange(
                "GetInputMute",
                json!({"inputName":"Studio mic"}),
                json!({"inputMuted":true}),
            )
            .await;
        }
    }
}
