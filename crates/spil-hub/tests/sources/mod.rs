use super::*;
use std::fs;

mod locked;

const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5"/></svg>"#;

async fn sources(hub: &Server, admin: &str) -> Value {
    let response = hub.get("sources", admin).await;
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

async fn plan(hub: &Server, admin: &str, body: &Value) -> Value {
    let response = hub
        .post("sources/plan", admin, body.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

#[tokio::test]
async fn approvals_are_admin_only_private_and_public_https_only() {
    let hub = Server::start(false).await;
    assert_eq!(hub.get("sources", "").await.status(), 401);
    let request = json!({"source":"https://cdn.invalid/key.svg?q=private-value","kind":"icon","refresh":true});
    let approval = json!({"host":"cdn.invalid"});
    let admin = hub.login().await;
    let window: Value = hub
        .post(
            "pair/open",
            &admin,
            json!({
                "name":"Screen","scopes":["surface:press"],"profiles":[],"buttons":[]
            }),
        )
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
    let screen = hub.cookies(
        hub.post("pair/browser", "", json!({"token":token,"fingerprint":pin}))
            .send()
            .await
            .unwrap(),
    );
    assert_eq!(hub.get("sources", &screen).await.status(), 403);
    for (path, body) in [
        ("sources/approve", &approval),
        ("sources/plan", &request),
        ("sources/apply", &request),
    ] {
        assert_eq!(
            hub.post(path, "", body.clone())
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
        assert_eq!(
            hub.post(path, &screen, body.clone())
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
    }

    fs::write(
        hub._dir.path().join("spil.d/assets-fetch.json"),
        r#"{"approved_hosts":["cdn.invalid"]}"#,
    )
    .unwrap();
    let mut offline = request.clone();
    offline["refresh"] = json!(false);
    let unapproved = plan(&hub, &admin, &offline).await;
    assert_eq!(unapproved["blocked"], true);
    assert_eq!(unapproved["host"], "cdn.invalid");
    assert!(!unapproved.to_string().contains("private-value"));
    assert!(
        sources(&hub, &admin).await["audit"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let denied = plan(&hub, &admin, &request).await;
    assert_eq!(denied["blocked"], true);
    assert_eq!(denied["host"], "cdn.invalid");
    assert!(denied["message"].as_str().unwrap().contains("approv"));
    let list = sources(&hub, &admin).await;
    assert_eq!(list["approved_hosts"], json!([]));
    assert!(list["audit"].to_string().contains("cdn.invalid"));
    assert!(!format!("{denied}{list}").contains("private-value"));
    let audit = fs::read(hub._dir.path().join("spil.private/assets-audit.db")).unwrap();
    assert!(!String::from_utf8_lossy(&audit).contains("private-value"));
    let approve = |body| hub.post("sources/approve", &admin, body).send();
    for host in [
        "localhost",
        "camera.local",
        "127.1",
        "169.254.169.254",
        "[::1]",
        "10.0.0.1",
        "cdn.invalid:80",
        "*.invalid",
        "cdn.invalid/a",
        "https://cdn.invalid",
        "cdn.invalid?key=private-value",
    ] {
        assert!(
            approve(json!({"host":host}))
                .await
                .unwrap()
                .status()
                .is_client_error(),
            "{host}"
        );
    }
    assert!(
        approve(json!({"host":"cdn.invalid","allow_lan_hosts":[]}))
            .await
            .unwrap()
            .status()
            .is_client_error()
    );
    let policy = hub._dir.path().join("spil.private/assets-fetch.json");
    assert!(!policy.exists());
    for _ in 0..2 {
        assert_eq!(approve(approval.clone()).await.unwrap().status(), 204);
    }
    let saved: Value = serde_json::from_slice(&fs::read(&policy).unwrap()).unwrap();
    assert_eq!(saved["approved_hosts"], json!(["cdn.invalid"]));
    assert_eq!(saved["allow_lan_hosts"], json!([]));
    let before = sources(&hub, &admin).await;
    let preview = plan(&hub, &admin, &offline).await;
    assert_eq!(preview["after"], Value::Null);
    assert_eq!(preview["host"], "cdn.invalid");
    assert_eq!(preview["blocked"], false);
    let http = json!({"source":"http://cdn.invalid/key.svg","kind":"icon","refresh":false});
    assert_eq!(plan(&hub, &admin, &http).await["blocked"], true);
    assert_eq!(sources(&hub, &admin).await, before);
    assert!(!hub._dir.path().join("spil.d/assets.lock.yaml").exists());
    let lan = json!([{"host":"bell.local","scheme":"http","port":8123,"cidr":"192.168.10.0/24"}]);
    fs::write(
        &policy,
        json!({
            "approved_hosts":["bell.local"],"allow_lan_hosts":lan,"max_redirects":1
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        approve(json!({"host":"bell.local"}))
            .await
            .unwrap()
            .status(),
        400
    );
    let (a, b) = tokio::join!(approve(approval), approve(json!({"host":"OTHER.invalid"})));
    assert_eq!(a.unwrap().status(), 204);
    assert_eq!(b.unwrap().status(), 204);
    let saved: Value = serde_json::from_slice(&fs::read(&policy).unwrap()).unwrap();
    assert_eq!(saved["allow_lan_hosts"], lan);
    assert_eq!(saved["max_redirects"], 1);
    let hosts = saved["approved_hosts"].as_array().unwrap();
    for host in ["bell.local", "cdn.invalid", "other.invalid"] {
        assert!(hosts.contains(&json!(host)));
    }
}

#[tokio::test]
async fn preview_never_publishes_and_apply_checks_reviewed_bytes_and_author_pins() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    let root = hub._dir.path().join("spil.d");
    let lock = root.join("assets.lock.yaml");
    let source = "assets/key.svg";
    let path = root.join(source);
    fs::write(&path, SVG).unwrap();
    let first = spil_assets::hash(SVG.as_bytes());
    let mut request = json!({"source":source,"kind":"icon","refresh":false});
    let preview = plan(&hub, &admin, &request).await;
    assert_eq!(preview["blocked"], false);
    assert_eq!(preview["before"], Value::Null);
    assert_eq!(preview["after"], json!(first));
    assert_eq!(preview["size"], SVG.len());
    assert!(!lock.exists());
    let store = spil_assets::Store::open(&root).unwrap();
    assert!(store.read(first).is_err());
    let apply = |body: &Value| hub.post("sources/apply", &admin, body.clone()).send();
    for bad in [
        "assets/../key.svg",
        "../assets/key.svg",
        "https://user@cdn.invalid/key.svg",
        "file:///key.svg",
    ] {
        let body = json!({"source":bad,"kind":"icon","refresh":false});
        assert_eq!(apply(&body).await.unwrap().status(), 400);
    }
    let entry: Value = apply(&request)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        entry,
        json!({"source":source,"kind":"icon","hash":first,"size":SVG.len()})
    );
    assert_eq!(sources(&hub, &admin).await["entries"], json!([entry]));
    let old = fs::read(&lock).unwrap();
    request["refresh"] = json!(true);
    fs::write(&path, format!("{SVG}\n")).unwrap();
    let change = plan(&hub, &admin, &request).await;
    assert_eq!(change["before"], json!(first));
    assert_ne!(change["after"], change["before"]);
    assert!(apply(&request).await.unwrap().status().is_client_error());
    request["expected"] = change["after"].clone();
    fs::write(&path, format!("{SVG} ")).unwrap();
    assert_eq!(apply(&request).await.unwrap().status(), 409);
    fs::write(&path, format!("{SVG}\n")).unwrap();
    fs::create_dir(root.join("buttons")).unwrap();
    let pin = root.join("buttons/key.yaml");
    let authored = format!("id: key\nicon: {{ path: {source}, sha256: {first} }}\n");
    fs::write(&pin, &authored).unwrap();
    assert_eq!(plan(&hub, &admin, &request).await["blocked"], true);
    assert_eq!(apply(&request).await.unwrap().status(), 409);
    request["refresh"] = json!(false);
    assert_eq!(apply(&request).await.unwrap().status(), 409);
    assert_eq!(fs::read(&lock).unwrap(), old);
    assert_eq!(fs::read_to_string(&pin).unwrap(), authored);
    fs::remove_file(pin).unwrap();
    request["refresh"] = json!(true);
    let applied: Value = apply(&request)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(applied["hash"], change["after"]);
    assert_eq!(store.read(first).unwrap(), SVG.as_bytes());
    let list = sources(&hub, &admin).await;
    assert_eq!(list["entries"], json!([applied]));
    assert!(list["audit"].to_string().contains(source));
}

#[tokio::test]
async fn variant_sound_pins_and_unreadable_buttons_fail_closed() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    let root = hub._dir.path().join("spil.d");
    let buttons = root.join("buttons");
    fs::create_dir(&buttons).unwrap();
    let button = buttons.join("doorbell.yml");
    let sound = "assets/doorbell.wav";
    let mut bytes = b"RIFF$\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\0\0\0".to_vec();
    bytes[4..8].copy_from_slice(&1636u32.to_le_bytes());
    bytes[40..44].copy_from_slice(&1600u32.to_le_bytes());
    bytes.resize(1644, 0);
    fs::write(root.join(sound), &bytes).unwrap();
    let request =
        json!({"source":sound,"kind":"sound","refresh":false,"expected":spil_assets::hash(&bytes)});
    let apply = || hub.post("sources/apply", &admin, request.clone()).send();
    fs::write(&button,json!({
        "id":"bell","variants":[{"when":{"state":"pc.ready","eq":true},"actions":[
            {"connector":"pc","action":"audio.play","params":{"sound":{"path":sound,"sha256":spil_assets::hash(b"pinned")}}}
        ]}]
    }).to_string()).unwrap();
    assert_eq!(apply().await.unwrap().status(), 409);
    fs::write(&button, "invalid: [").unwrap();
    assert!(apply().await.unwrap().status().is_client_error());
    assert!(!root.join("assets.lock.yaml").exists());
    fs::remove_file(button).unwrap();
    assert_eq!(apply().await.unwrap().status(), 200);
}
