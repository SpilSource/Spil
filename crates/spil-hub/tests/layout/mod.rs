use super::*;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Screen = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;
async fn recv(screen: &mut Screen) -> Value {
    let frame = tokio::time::timeout(Duration::from_secs(3), screen.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    serde_json::from_slice(&frame.into_data()).unwrap()
}

async fn send(screen: &mut Screen, body: Value) {
    screen.send(Message::text(body.to_string())).await.unwrap();
}

async fn connect(hub: &Server, cookie: &str) -> Screen {
    let mut request = format!("{}/ws", hub.origin.replace("http://", "ws://"))
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", hub.origin.parse().unwrap());
    request
        .headers_mut()
        .insert("cookie", cookie.parse().unwrap());
    let (mut screen, _) = connect_async(request).await.unwrap();
    send(&mut screen,json!({"jsonrpc":"2.0","id":1,"method":"session.hello","params":{
        "kind":"web-layout","role":"surface","protocol_version":1,"node_version":"test",
        "capabilities":{"surfaces":[{"kind":"web-layout","id":"remote","display":{"type":"rich"},"grid":{"cols":2,"rows":1},"controls":[
            {"id":"a","at":{"col":0,"row":0},"kind":"button"},
            {"id":"b","at":{"col":1,"row":0},"kind":"button"}]}]}
    }})).await;
    assert_eq!(recv(&mut screen).await["result"]["negotiated_version"], 1);
    send(
        &mut screen,
        json!({"jsonrpc":"2.0","id":2,"method":"state.snapshot","params":{"stream":"layout"}}),
    )
    .await;
    let snapshot = recv(&mut screen).await;
    assert_eq!(snapshot["result"]["stream"], "layout", "{snapshot}");
    assert_eq!(snapshot["result"]["entries"], json!({}));
    screen
}

async fn press(screen: &mut Screen, id: &str) {
    for kind in ["down", "up"] {
        send(screen,json!({"jsonrpc":"2.0","method":"input.event","params":{"surface":"remote","control":id,"event":{"type":kind}}})).await;
    }
}

async fn until(screen: &mut Screen, method: &str) -> Value {
    for _ in 0..24 {
        let frame = recv(screen).await;
        if frame["method"] == method {
            return frame["params"].clone();
        }
    }
    unreachable!("expected {method}")
}

pub(super) async fn configure(hub: &Server, cookie: &str, config: Value) {
    let view: Value = hub.get("config", cookie).await.json().await.unwrap();
    let mut draft = json!({"base":view["revision"],"config":config});
    let plan: Value = hub
        .post("config/plan", cookie, draft.clone())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(plan["errors"], json!([]));
    draft["token"] = plan["token"].clone();
    draft["message"] = json!("Configure layouts");
    assert_eq!(
        hub.post("config/apply", cookie, draft)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
}

#[tokio::test]
async fn pages_are_independent_but_their_reusable_controls_share_live_state() {
    let hub = Server::start(false).await;
    let cookie = hub.login().await;
    let config = json!({
        "buttons":{
            "light":{"id":"light","label":["Light: ",{"state":"mock.lamp"}],"active_when":{"state":"mock.lamp","eq":true},"actions":[{"connector":"mock","action":"toggle","params":{"key":"lamp"}}]},
            "next":{"id":"next","label":"Next","actions":[{"navigate":"sub"}]},
            "prev":{"id":"prev","label":"Back","actions":["back"]}
        },
        "pages":{
            "main":{"id":"main","placements":[{"button":"light","at":{"col":0,"row":0}},{"button":"next","at":{"col":1,"row":0}}]},
            "sub":{"id":"sub","placements":[{"button":"prev","at":{"col":0,"row":0}},{"button":"light","at":{"col":1,"row":0}}]}
        },
        "profiles":{"desk":{"id":"desk","home":"main","pages":["main","sub"]}}
    });
    configure(&hub, &cookie, config).await;
    let mut a = connect(&hub, &cookie).await;
    let mut b = connect(&hub, &cookie).await;
    for screen in [&mut a, &mut b] {
        assert_eq!(until(screen, "layout.changed").await["page"], "main");
        let diff = until(screen, "render.diff").await;
        assert_eq!(diff["controls"][0]["content"]["active"], false);
        assert_eq!(diff["controls"][1]["content"]["label"], "Next");
    }
    press(&mut a, "b").await;
    assert_eq!(until(&mut a, "layout.changed").await["page"], "sub");
    let sub = until(&mut a, "render.diff").await;
    assert_eq!(sub["controls"][0]["content"]["label"], "Back");
    press(&mut a, "b").await;
    for (screen, control) in [(&mut a, "b"), (&mut b, "a")] {
        let mut reflected = false;
        for _ in 0..8 {
            let diff = until(screen, "render.diff").await;
            if diff["controls"].as_array().unwrap().iter().any(|key| {
                key["control"] == control
                    && key["content"]["label"] == "Light: true"
                    && key["content"]["active"] == true
            }) {
                reflected = true;
                break;
            }
        }
        assert!(reflected);
    }
    press(&mut a, "a").await;
    assert_eq!(until(&mut a, "layout.changed").await["page"], "main");
}

#[tokio::test]
async fn first_true_variant_runs_once_then_unavailable_control_loses_feedback() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    configure(&hub, &admin, json!({
        "buttons":{"light":{"id":"light","label":["Light: ",{"state":"mock.lamp"}],
            "available_when":{"state":"mock.lamp","eq":false},
            "actions":[{"connector":"pc","action":"media.play_pause"}],
            "variants":[
                {"when":{"state":"pc.os","eq":"windows"},"actions":["home"]},
                {"when":{"state":"mock.lamp","eq":false},"actions":[{"connector":"mock","action":"toggle","params":{"key":"lamp"}}]},
                {"when":{"state":"mock.lamp","eq":false},"actions":["home"]}
            ]}},
        "pages":{"main":{"id":"main","placements":[{"button":"light","at":{"col":0,"row":0}}]}},
        "profiles":{"desk":{"id":"desk","home":"main"}}
    })).await;
    let mut screen = connect(&hub, &admin).await;
    let first = until(&mut screen, "render.diff").await;
    assert_eq!(first["controls"][0]["content"]["available"], true);
    press(&mut screen, "a").await;
    let mut done = false;
    for _ in 0..6 {
        let diff = until(&mut screen, "render.diff").await;
        let key = &diff["controls"][0]["content"];
        if key["activity"] == "done" {
            done = true;
        }
        if done && key["activity"] == "idle" {
            assert_eq!(key["label"], "Light: true");
            assert_eq!(key["available"], false);
            return;
        }
    }
    unreachable!("expected Done followed by Idle");
}

#[tokio::test]
async fn scoped_surface_cannot_select_another_profile_or_finish_a_gesture_after_reload() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    let mut config = json!({
        "buttons":{
            "light":{"id":"light","label":["Light: ",{"state":"mock.lamp"}],"actions":[{"connector":"mock","action":"toggle","params":{"key":"lamp"}}]},
            "private":{"id":"private","label":"Private","actions":["home"]}
        },
        "pages":{
            "main":{"id":"main","placements":[{"button":"light","at":{"col":0,"row":0}}]},
            "bar":{"id":"bar","placements":[{"button":"private","at":{"col":0,"row":0}}]}
        },
        "profiles":{"desk":{"id":"desk","home":"main","dock":"bar"},"hidden":{"id":"hidden","home":"bar"},"studio":{"id":"studio","home":"bar"}}
    });
    configure(&hub, &admin, config.clone()).await;
    let opts = json!({"name":"Kitchen","profiles":["studio","desk"],"buttons":["light"],"scopes":["surface:press"]});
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
    let mut screen = connect(&hub, &cookie).await;
    let info = until(&mut screen, "layout.changed").await;
    assert_eq!(info["profiles"], json!(["desk"]));
    assert_eq!(info["dock_cols"], 1);
    let diff = until(&mut screen, "render.diff").await;
    assert_eq!(diff["controls"][1]["content"]["type"], "clear");
    send(&mut screen,json!({"jsonrpc":"2.0","method":"layout.select","params":{"type":"pin","profile":"hidden"}})).await;
    let event = |kind: &str| json!({"jsonrpc":"2.0","method":"input.event","params":{"surface":"remote","control":"a","event":{"type":kind}}});
    send(&mut screen, event("down")).await;
    send(
        &mut screen,
        json!({"jsonrpc":"2.0","id":3,"method":"action.invoke","params":{}}),
    )
    .await;
    assert_eq!(recv(&mut screen).await["id"], 3);
    config["pages"]["main"]["title"] = json!("Replaced");
    configure(&hub, &admin, config).await;
    assert_eq!(
        until(&mut screen, "layout.changed").await["title"],
        "Replaced"
    );
    until(&mut screen, "render.diff").await;
    send(&mut screen, event("up")).await;
    send(
        &mut screen,
        json!({"jsonrpc":"2.0","method":"layout.select","params":{"type":"pin","profile":"desk"}}),
    )
    .await;
    assert_eq!(recv(&mut screen).await["params"]["pinned"], true);
    let saved: Value = hub.get("config", &admin).await.json().await.unwrap();
    let test = hub
        .post(
            "config/test",
            &admin,
            json!({"base":saved["revision"],"id":"light"}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(test.status(), 204);
    let diff = until(&mut screen, "render.diff").await;
    assert_eq!(diff["controls"][0]["content"]["label"], "Light: true");
}
