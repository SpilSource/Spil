use super::*;
use tokio::time::timeout;

fn manifest(display: Value) -> Value {
    json!({"id":"pad","kind":"mini","display":display,"grid":{"cols":2,"rows":1},"controls":[
        {"id":"knob","kind":"encoder","at":{"col":0,"row":0}},
        {"id":"key","kind":"button","at":{"col":1,"row":0}}
    ]})
}

fn hello(display: Value) -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"session.hello","params":{
        "kind":"simulator","role":"surface","protocol_version":1,"node_version":"test",
        "capabilities":{"surfaces":[manifest(display)]}
    }})
}

fn snapshot() -> Message {
    Message::text(
        json!({"jsonrpc":"2.0","id":2,"method":"state.snapshot","params":{"stream":"layout"}})
            .to_string(),
    )
}

fn read(msg: Message) -> Value {
    serde_json::from_slice(&msg.into_data()).unwrap()
}

#[tokio::test]
async fn pinned_sdk_receives_only_its_live_bitmap_assets() {
    use spil_surface_sdk::{ControlContent, ControlId, SecretString, SurfaceClient};
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let issue = || async {
        hub.post(
            "surfaces/token",
            &admin,
            json!({"name":"Pad","scopes":["surface:press"],"profiles":[],"buttons":[]}),
        )
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap()
    };
    let info = issue().await;
    let other = issue().await;
    super::layout::configure(&hub,&admin,json!({
        "buttons":{"light":{"id":"light","label":"Lamp","active_when":{"state":"mock.lamp","eq":true},"actions":[{"connector":"mock","action":"toggle","params":{"key":"lamp"}}]}},
        "pages":{"main":{"id":"main","placements":[{"button":"light","at":{"col":0,"row":0}}]}},
        "profiles":{"desk":{"id":"desk","home":"main"}}
    })).await;
    let token = info["token"].as_str().unwrap();
    let client = SurfaceClient::connect(
        &hub.origin,
        info["fingerprint"].as_str().unwrap(),
        SecretString::new(token.to_owned()),
        serde_json::from_value(manifest(json!({"type":"bitmap","w":64,"h":48}))).unwrap(),
    )
    .unwrap();
    let mut render = client.watch();
    let key = ControlId::from("knob");
    let hash = {
        let view = timeout(Duration::from_secs(5), render.wait_for(|r| r.online()))
            .await
            .unwrap()
            .unwrap();
        let ControlContent::Bitmap { asset } = view.controls[&key] else {
            panic!("expected bitmap")
        };
        asset
    };
    let get = |token: &str| {
        hub.client
            .get(format!("{}/assets/sha256/{}", hub.origin, hash.hex()))
            .bearer_auth(token)
            .send()
    };
    assert_eq!(
        get(other["token"].as_str().unwrap())
            .await
            .unwrap()
            .status(),
        403
    );
    let png = get(token).await.unwrap();
    assert_eq!(png.status(), 200);
    let bytes = png.bytes().await.unwrap();
    assert_eq!(spil_assets::hash(&bytes), hash);
    assert_eq!(&bytes[16..24], &[0, 0, 0, 64, 0, 0, 0, 48]);
    client.tap(key.clone()).await.unwrap();
    timeout(Duration::from_secs(5),render.wait_for(|r|r.online() && matches!(r.controls.get(&key),Some(ControlContent::Bitmap{asset}) if *asset!=hash))).await.unwrap().unwrap();
    assert_eq!(
        hub.post("devices/revoke", &admin, json!({"id":info["id"]}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(get(token).await.unwrap().status(), 401);
}

#[tokio::test]
async fn simulator_compacts_sparse_pages_and_wraps_without_invoking_hidden_controls() {
    let hub = Server::start(false).await;
    let cookie = hub.login().await;
    super::layout::configure(
        &hub,
        &cookie,
        json!({
            "buttons":{"a":{"id":"a","label":"A","actions":["back"]},
                       "b":{"id":"b","label":"B","actions":["back"]},
                       "c":{"id":"c","label":"C","actions":["back"]}},
            "pages":{"main":{"id":"main","placements":[
                {"button":"c","at":{"col":3,"row":3}},
                {"button":"a","at":{"col":0,"row":0}},
                {"button":"b","at":{"col":1,"row":2}}]}},
            "profiles":{"desk":{"id":"desk","home":"main"}}
        }),
    )
    .await;
    let mut request = format!("{}/ws", hub.origin.replace("http://", "ws://"))
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", hub.origin.parse().unwrap());
    request
        .headers_mut()
        .insert("cookie", cookie.parse().unwrap());
    let (mut socket, _) = connect_async(request).await.unwrap();
    socket
        .send(Message::text(hello(json!({"type":"rich"})).to_string()))
        .await
        .unwrap();
    assert_eq!(
        read(socket.next().await.unwrap().unwrap())["result"]["negotiated_version"],
        1
    );
    socket.send(snapshot()).await.unwrap();
    assert_eq!(
        read(socket.next().await.unwrap().unwrap())["result"]["stream"],
        "layout"
    );
    for label in ["A", "B", "C", "A"] {
        let diff = timeout(Duration::from_secs(3), async {
            loop {
                let msg = read(socket.next().await.unwrap().unwrap());
                if msg["method"] == "render.diff" {
                    break msg;
                }
            }
        })
        .await
        .unwrap();
        let controls = &diff["params"]["controls"];
        assert_eq!(controls[0]["content"]["label"], label);
        assert!(
            controls[1]["content"]["label"]
                .as_str()
                .unwrap()
                .starts_with("More")
        );
        for kind in ["down", "up"] {
            socket.send(Message::text(json!({"jsonrpc":"2.0","method":"input.event","params":{"surface":"pad","control":"key","event":{"type":kind}}}).to_string())).await.unwrap();
        }
    }
}

#[tokio::test]
async fn external_press_token_is_restricted_and_revoked_live() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let issue = |scopes: Value| {
        hub.post(
            "surfaces/token",
            &admin,
            json!({"name":"Mini","scopes":scopes,"profiles":["desk"],"buttons":["light"]}),
        )
        .send()
    };
    assert_eq!(issue(json!(["admin"])).await.unwrap().status(), 400);
    let response = issue(json!(["surface:press"])).await.unwrap();
    assert_eq!(response.status(), 200);
    let info: Value = response.json().await.unwrap();
    let config = json!({
        "buttons":{
            "light":{"id":"light","label":"Lamp","active_when":{"state":"mock.lamp","eq":true},"actions":[{"connector":"mock","action":"toggle","params":{"key":"lamp"}}]},
            "hidden":{"id":"hidden","label":"Restricted","actions":["back"]}
        },
        "pages":{"main":{"id":"main","placements":[{"button":"hidden","at":{"col":0,"row":0}},{"button":"light","at":{"col":1,"row":0}}]}},
        "profiles":{"desk":{"id":"desk","home":"main"}},
        "surfaces":{"kind:mini":{"pages":{"main":{"key":"hidden","knob":"light"}}}}
    });
    super::layout::configure(&hub, &admin, config).await;
    let addr = hub.origin.strip_prefix("https://").unwrap();
    let open = || async {
        let cfg = spil_pki::client_config(info["fingerprint"].as_str().unwrap(), None).unwrap();
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let stream = tokio_rustls::TlsConnector::from(std::sync::Arc::new(cfg))
            .connect("localhost".try_into().unwrap(), tcp)
            .await
            .unwrap();
        client_async(format!("wss://{addr}/surface"), stream)
            .await
            .unwrap()
            .0
    };
    let mut pad = open().await;
    let mut message = hello(json!({"type":"led"}));
    message["params"]["kind"] = json!("mini");
    message["params"]["credential"] = json!({"type":"bearer","token":info["token"]});
    pad.send(Message::text(message.to_string())).await.unwrap();
    let welcome = read(pad.next().await.unwrap().unwrap());
    assert_eq!(welcome["result"]["scopes"], json!(["surface:press"]));
    assert_eq!(welcome["result"]["node_id"], info["id"]);
    pad.send(snapshot()).await.unwrap();
    assert_eq!(
        read(pad.next().await.unwrap().unwrap())["result"]["entries"],
        json!({})
    );
    assert_eq!(
        read(pad.next().await.unwrap().unwrap())["params"]["profile"],
        "desk"
    );
    let render = read(pad.next().await.unwrap().unwrap());
    assert_eq!(
        render["params"]["controls"],
        json!([
            {"control":"knob","content":{"type":"led","on":false}},
            {"control":"key","content":{"type":"clear"}}
        ])
    );
    for control in ["invalid", "key", "knob"] {
        pad.send(Message::text(json!({"jsonrpc":"2.0","method":"input.event","params":{"surface":"pad","control":control,"event":{"type":"turn","delta":1}}}).to_string())).await.unwrap();
    }
    let changed = timeout(Duration::from_secs(3), pad.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(
        read(changed)["params"]["controls"],
        json!([{"control":"knob","content":{"type":"led","on":true}}])
    );
    assert!(
        hub.post("devices/revoke", &admin, json!({"id":info["id"]}))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert!(!matches!(
        timeout(Duration::from_secs(3), pad.next()).await.unwrap(),
        Some(Ok(Message::Text(_)))
    ));
    let mut denied = open().await;
    denied
        .send(Message::text(message.to_string()))
        .await
        .unwrap();
    assert!(
        !matches!(timeout(Duration::from_secs(3),denied.next()).await.unwrap(),Some(Ok(Message::Text(ref text))) if text.contains("negotiated_version"))
    );
}

#[tokio::test]
async fn simulator_uses_a_layout_stream_and_recovers_on_a_new_snapshot() {
    let hub = Server::start(false).await;
    let cookie = hub.login().await;
    let mut request = format!("{}/ws", hub.origin.replace("http://", "ws://"))
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", hub.origin.parse().unwrap());
    request
        .headers_mut()
        .insert("cookie", cookie.parse().unwrap());
    let (mut socket, _) = connect_async(request).await.unwrap();
    socket
        .send(Message::text(hello(json!({"type":"rgb_led"})).to_string()))
        .await
        .unwrap();
    let welcome = read(socket.next().await.unwrap().unwrap());
    assert_eq!(welcome["result"]["negotiated_version"], 1, "{welcome}");
    for seq in 1..=2 {
        socket.send(snapshot()).await.unwrap();
        assert_eq!(
            read(socket.next().await.unwrap().unwrap())["result"]["stream"],
            "layout"
        );
        assert_eq!(
            read(socket.next().await.unwrap().unwrap())["method"],
            "layout.changed"
        );
        let diff = read(socket.next().await.unwrap().unwrap());
        assert_eq!(diff["params"]["seq"], seq);
        assert_eq!(diff["params"]["controls"].as_array().unwrap().len(), 2);
    }
}
