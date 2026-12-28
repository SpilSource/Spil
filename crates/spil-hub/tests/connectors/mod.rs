use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn sdk_worker_sends_declared_events_and_actions_to_the_pinned_hub() {
    use spil_connector_sdk::{ChannelConnector, Client};
    use spil_protocol::{ActionPhase, ConnectorEvent, SecretString, StateValue};
    use tokio::sync::{broadcast, mpsc, watch};
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let token = "A1".repeat(24);
    secret(&hub, &admin, "counter_token", &token).await;
    apply(&hub,&admin,json!({
        "connectors":{"counter":{"type":"external","id":"counter","token":{"secret":"counter_token"}}},
        "buttons":{"increment":{"id":"increment","available_when":{"state":"counter.count","eq":0},"actions":[{"connector":"counter","action":"increment"}]}}
    })).await;
    let status: Value = hub.get("session", &admin).await.json().await.unwrap();
    let endpoint = format!("{}/connector", hub.origin.replacen("https:", "wss:", 1));
    let client = Client::new(
        &endpoint,
        status["fingerprint"].as_str(),
        SecretString::new(token),
    )
    .unwrap();
    let caps = serde_json::from_value(json!({
        "actions":[{"id":"increment","title":"Increment","params_schema":{},"side_effect":"local"}],
        "state":[{"key":"count","ty":{"type":"number"}}],
        "events":[{"id":"ready","payload_schema":{}}]
    }))
    .unwrap();
    let (send, mut requests) = mpsc::channel(1);
    let (_publish, state) = watch::channel(Some(std::sync::Arc::new(
        std::collections::BTreeMap::from([("count".into(), StateValue::Known(json!(0)))]),
    )));
    let (events, _) = broadcast::channel(1);
    let worker = ChannelConnector::new("counter", caps, send, state).with_events(events.clone());
    let task = tokio::spawn(async move { client.run(&worker).await });
    let server = &hub;
    let cookie = &admin;
    let wait = |event: bool| async move {
        loop {
            let list: Value = server.get("connectors", cookie).await.json().await.unwrap();
            assert!(!list.to_string().contains("private payload"));
            if list[0]["online"] == true && (!event || list[0]["last_event"] == "ready") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), wait(false))
        .await
        .unwrap();
    events
        .send(ConnectorEvent {
            event: "ready".into(),
            payload: json!("private payload"),
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), wait(true))
        .await
        .unwrap();
    let view: Value = hub.get("config", &admin).await.json().await.unwrap();
    let invoke = hub
        .post(
            "config/test",
            &admin,
            json!({"base":view["revision"],"id":"increment"}),
        )
        .send();
    let respond = async {
        let (call, reply) = requests.recv().await.unwrap();
        assert_eq!(call.action, "increment");
        reply.send(ActionPhase::Done).unwrap();
    };
    let (result, ()) = tokio::join!(invoke, async {
        tokio::time::timeout(Duration::from_secs(3), respond)
            .await
            .unwrap()
    });
    assert_eq!(result.unwrap().status(), 204);
    task.abort();
}

#[tokio::test]
async fn ha_vault_auth_paged_entities_and_service_calls_share_one_session() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    secret(&hub, &admin, "ha_token", "fake-ha-test-secret").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    apply(&hub,&admin,json!({
        "connectors":{"ha":{"id":"ha","type":"home_assistant","url":format!("ws://{}/api/websocket",listener.local_addr().unwrap()),"token":{"secret":"ha_token"}}},
        "buttons":{"lights":{"id":"lights","available_when":{"state":"ha.sensor.hall_53","gt":10},"actions":[{"connector":"ha","action":"call_service","params":{"domain":"light","service":"turn_on","target":{"entity_id":"light.desk"}}}]}}
    })).await;
    let (tcp, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut ha = tokio_tungstenite::accept_async(tcp).await.unwrap();
    let read = |msg: Message| serde_json::from_slice::<Value>(&msg.into_data()).unwrap();
    let send = |data: Value| Message::text(data.to_string());
    ha.send(send(json!({"type":"auth_required"})))
        .await
        .unwrap();
    assert_eq!(
        read(ha.next().await.unwrap().unwrap())["access_token"],
        "fake-ha-test-secret"
    );
    ha.send(send(json!({"type":"auth_ok"}))).await.unwrap();
    let entities: Vec<_> = (0..55)
        .map(|i| json!({"entity_id":format!("sensor.hall_{i:02}"),"state":i.to_string()}))
        .collect();
    for (name, result) in [
        ("subscribe_events", Value::Null),
        ("get_states", json!(entities)),
    ] {
        let req = read(ha.next().await.unwrap().unwrap());
        assert_eq!(req["type"], name);
        ha.send(send(
            json!({"id":req["id"],"type":"result","success":true,"result":result}),
        ))
        .await
        .unwrap();
    }
    let search = async {
        loop {
            let page: Value = hub
                .get("connectors/catalog?id=ha&query=HALL&offset=50", &admin)
                .await
                .json()
                .await
                .unwrap();
            if page["total"] == 55 {
                break page;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let page = tokio::time::timeout(Duration::from_secs(3), search)
        .await
        .unwrap();
    assert_eq!(page["keys"].as_array().unwrap().len(), 5);
    assert_eq!(page["keys"][3]["key"], "ha.sensor.hall_53");
    assert_eq!(page["keys"][3]["ty"]["type"], "number");
    let view: Value = hub.get("config", &admin).await.json().await.unwrap();
    let invoke = hub
        .post(
            "config/test",
            &admin,
            json!({"base":view["revision"],"id":"lights"}),
        )
        .send();
    let call = async {
        let request = read(ha.next().await.unwrap().unwrap());
        assert_eq!(request["type"], "call_service");
        assert_eq!(request["target"]["entity_id"], "light.desk");
        ha.send(send(
            json!({"id":request["id"],"type":"result","success":true,"result":null}),
        ))
        .await
        .unwrap();
    };
    let (response, _) = tokio::join!(invoke, async {
        tokio::time::timeout(Duration::from_secs(3), call)
            .await
            .unwrap()
    });
    assert_eq!(response.unwrap().status(), 204);
}

#[tokio::test]
async fn pinned_external_connector_is_scoped_to_its_id_and_disconnected_on_rotation() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let password = "long-alphanumeric-value-used-only-in-this-test";
    secret(&hub, &admin, "weather", password).await;
    apply(&hub,&admin,json!({
        "connectors":{"weather":{"type":"external","id":"weather","token":{"secret":"weather"}}},
        "buttons":{"read":{"id":"read","available_when":{"state":"weather.raining","eq":false},"actions":[{"connector":"weather","action":"sample"}]}}
    })).await;
    let status: Value = hub.get("session", &admin).await.json().await.unwrap();
    let addr = hub.origin.strip_prefix("https://").unwrap();
    let open = || async {
        let cfg = spil_pki::client_config(status["fingerprint"].as_str().unwrap(), None).unwrap();
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let stream = tokio_rustls::TlsConnector::from(std::sync::Arc::new(cfg))
            .connect("localhost".try_into().unwrap(), tcp)
            .await
            .unwrap();
        client_async(format!("wss://{addr}/connector"), stream)
            .await
            .unwrap()
            .0
    };
    let hello = |name: &str| {
        Message::text(json!({"jsonrpc":"2.0","id":1,"method":"session.hello","params":{
        "role":"connector","kind":name,"node_version":"test","protocol_version":1,
        "credential":{"type":"bearer","token":password},
        "capabilities":{"actions":[{"id":"sample","title":"Sample","params_schema":{},"side_effect":"none"}],
            "state":[{"key":"raining","ty":{"type":"bool"}}]}
    }}).to_string())
    };
    let mut wrong = open().await;
    wrong.send(hello("other")).await.unwrap();
    assert!(
        !matches!(wrong.next().await, Some(Ok(Message::Text(text))) if text.contains("negotiated_version"))
    );
    let mut peer = open().await;
    peer.send(hello("weather")).await.unwrap();
    let read = |msg: Message| serde_json::from_slice::<Value>(&msg.into_data()).unwrap();
    assert_eq!(
        read(peer.next().await.unwrap().unwrap())["result"]["node_id"],
        "weather"
    );
    let sync = read(peer.next().await.unwrap().unwrap());
    assert_eq!(sync["method"], "state.snapshot");
    let mut duplicate = open().await;
    duplicate.send(hello("weather")).await.unwrap();
    assert!(!matches!(
        tokio::time::timeout(Duration::from_secs(3), duplicate.next()).await.unwrap(),
        Some(Ok(Message::Text(text))) if text.contains("negotiated_version")
    ));
    peer.send(Message::text(
        json!({"jsonrpc":"2.0","id":sync["id"],"result":{
            "stream":"weather","seq":1,"entries":{"raining":{"status":"known","value":false}}
        }})
        .to_string(),
    ))
    .await
    .unwrap();
    let catalog = async {
        loop {
            let page: Value = hub
                .get("connectors/catalog?id=weather&query=rain&offset=0", &admin)
                .await
                .json()
                .await
                .unwrap();
            if page["total"] == 1 {
                break page;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let page = tokio::time::timeout(Duration::from_secs(3), catalog)
        .await
        .unwrap();
    assert_eq!(page["keys"][0]["key"], "weather.raining");
    let view: Value = hub.get("config", &admin).await.json().await.unwrap();
    let invoke = || {
        hub.post(
            "config/test",
            &admin,
            json!({"base":view["revision"],"id":"read"}),
        )
        .send()
    };
    let answer = async {
        let request = read(peer.next().await.unwrap().unwrap());
        assert_eq!(request["params"]["action"], "sample");
        let id = &request["params"]["invocation"];
        peer.send(Message::text(
            json!({"jsonrpc":"2.0","id":request["id"],"result":{"invocation":id}}).to_string(),
        ))
        .await
        .unwrap();
        for phase in ["accepted", "running", "done"] {
            peer.send(Message::text(json!({"jsonrpc":"2.0","method":"action.lifecycle","params":{"invocation":id,"phase":{"type":phase}}}).to_string())).await.unwrap();
        }
    };
    let (result, answered) = tokio::join!(
        invoke(),
        tokio::time::timeout(Duration::from_secs(3), answer)
    );
    assert_eq!(result.unwrap().status(), 204);
    answered.unwrap();
    secret(
        &hub,
        &admin,
        "weather",
        "rotated-value-long-enough-to-use-in-tests",
    )
    .await;
    let next = tokio::time::timeout(Duration::from_secs(3), peer.next())
        .await
        .unwrap();
    assert!(!matches!(next, Some(Ok(Message::Text(_)))));
    assert!(!invoke().await.unwrap().status().is_success());
}

async fn apply(hub: &Server, cookie: &str, config: Value) {
    let view: Value = hub.get("config", cookie).await.json().await.unwrap();
    let mut draft = json!({"base":view["revision"],"config":config});
    let plan: Value = hub
        .post("config/plan", cookie, draft.clone())
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(plan["errors"], json!([]));
    draft["token"] = plan["token"].clone();
    draft["message"] = json!("Configure connectors");
    let response = hub
        .post("config/apply", cookie, draft)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
}

async fn secret(hub: &Server, cookie: &str, name: &str, value: &str) {
    let response = hub
        .post(
            "connectors/secret",
            cookie,
            json!({"name":name,"value":value}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
}

#[tokio::test]
async fn webhook_delivers_secret_only_to_configured_receiver_and_wakes_one_group_member() {
    let hub = Server::start(true).await;
    assert_eq!(hub.get("connectors", "").await.status(), 401);
    let admin = hub.login().await;
    secret(&hub, &admin, "door", "only-the-receiver-should-see-this").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let config = json!({
        "connectors":{
            "bell":{"type":"webhook","id":"bell","url":format!("http://{}/ring",listener.local_addr().unwrap()),"secrets":[{"secret":"door"}]},
            "boot":{"type":"wake_on_lan","id":"boot","members":{"desk":{"mac":"02:00:00:00:00:01","destination":udp.local_addr().unwrap().to_string()}}}
        },
        "buttons":{
            "ring":{"id":"ring","actions":[{"connector":"bell","action":"send","params":{"method":"POST","headers":{"X-Key":{"secret":"door"}},"body":{"event":"ring"}}}]},
            "wake":{"id":"wake","actions":[{"connector":"boot","action":"wake","params":{"member":"desk"}}]}
        }
    });
    apply(&hub, &admin, config).await;
    let view: Value = hub.get("config", &admin).await.json().await.unwrap();
    assert!(!view.to_string().contains("only-the-receiver"));
    assert_eq!(view["actions"]["bell"][0]["id"], "send");
    let invoke = |id: &str| {
        hub.post(
            "config/test",
            &admin,
            json!({"base":view["revision"],"id":id}),
        )
        .send()
    };
    let receive = async {
        let (mut client, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        while !bytes.ends_with(br#"{"event":"ring"}"#) {
            assert!(client.read_buf(&mut bytes).await.unwrap() > 0 && bytes.len() < 8192);
        }
        let request = String::from_utf8(bytes).unwrap().to_lowercase();
        assert!(request.starts_with("post /ring "));
        assert!(request.contains("x-key: only-the-receiver-should-see-this"));
        client
            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
    };
    let (result, received) = tokio::join!(
        invoke("ring"),
        tokio::time::timeout(Duration::from_secs(5), receive)
    );
    assert_eq!(result.unwrap().status(), 204);
    received.unwrap();
    assert_eq!(invoke("wake").await.unwrap().status(), 204);
    let mut buffer = [0; 128];
    let size = tokio::time::timeout(Duration::from_secs(2), udp.recv(&mut buffer))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(size, 102);
    assert_eq!(&buffer[6..size], &[2, 0, 0, 0, 0, 1].repeat(16));
    let sources =
        std::fs::read_to_string(hub._dir.path().join("spil.d/connectors/bell.yaml")).unwrap();
    assert!(!sources.contains("only-the-receiver"));
}

#[tokio::test]
async fn an_edit_device_cannot_redirect_a_vault_secret_or_undo_a_connector_change() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let opts = json!({"name":"Tablet","profiles":[],"buttons":[],"scopes":["surface:press","surface:edit"]});
    let window: Value = hub
        .post("pair/open", &admin, opts)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let (token, pin) = window["url"]
        .as_str()
        .unwrap()
        .split_once("#pair=")
        .unwrap()
        .1
        .split_once("&fingerprint=")
        .unwrap();
    let cookie = hub.cookies(
        hub.post("pair/browser", "", json!({"token":token,"fingerprint":pin}))
            .send()
            .await
            .unwrap(),
    );
    assert_eq!(hub.get("connectors", &cookie).await.status(), 403);
    let mut config = json!({"connectors":{"lamp":{"type":"webhook","id":"lamp","url":"https://example.org/hook","secrets":[{"secret":"lamp"}]}}});
    apply(&hub, &admin, config.clone()).await;
    let view: Value = hub.get("config", &cookie).await.json().await.unwrap();
    config["connectors"]["lamp"]["url"] = json!("https://example.net/hook");
    let draft = json!({"base":view["revision"],"config":config});
    assert_eq!(
        hub.post("config/plan", &cookie, draft)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        hub.post("config/undo", &cookie, json!({"base":view["revision"]}))
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        hub.post(
            "connectors/secret",
            &cookie,
            json!({"name":"lamp","value":"override"})
        )
        .send()
        .await
        .unwrap()
        .status(),
        403
    );
}
