#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Response};
use serde_json::{Value, json};
use spil_hub::{AppState, app};
use std::time::Duration;
use tokio_tungstenite::{
    client_async, connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};
use tower::ServiceExt;

struct Server {
    _dir: tempfile::TempDir,
    _child: tokio::process::Child,
    origin: String,
    client: Client,
}

const PASSWORD: &str = "correct horse battery staple";

impl Server {
    async fn start(tls: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let addr = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let scheme = if tls { "https" } else { "http" };
        let origin = format!("{scheme}://{addr}");
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_spil-hub"));
        cmd.current_dir(dir.path())
            .kill_on_drop(true)
            .env("SPIL_ADMIN_PASSWORD", PASSWORD)
            .args(["--bind", &addr.to_string(), "--origin", &origin]);
        if !tls {
            cmd.arg("--allow-http");
        } else {
            cmd.args(["--pc-members", "desk"]);
        }
        let mut child = cmd.spawn().unwrap();
        // A fresh private CA per test; only the browser simulation bypasses CA installation.
        let client = Client::builder()
            .no_proxy()
            .tls_danger_accept_invalid_certs(true)
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                assert!(
                    child.try_wait().unwrap().is_none(),
                    "hub rejected a configured origin"
                );
                if client
                    .get(format!("{origin}/api/health"))
                    .send()
                    .await
                    .is_ok()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        Self {
            _dir: dir,
            _child: child,
            origin,
            client,
        }
    }

    fn post(&self, path: &str, cookie: &str, body: Value) -> reqwest::RequestBuilder {
        self.client
            .post(format!("{}/api/{path}", self.origin))
            .header("cookie", cookie)
            .header("origin", &self.origin)
            .header("X-Spil-CSRF", "1")
            .json(&body)
    }

    async fn get(&self, path: &str, cookie: &str) -> Response {
        self.client
            .get(format!("{}/api/{path}", self.origin))
            .header("cookie", cookie)
            .send()
            .await
            .unwrap()
    }

    async fn login(&self) -> String {
        let response = self
            .post("login", "", json!({"password":PASSWORD}))
            .send()
            .await
            .unwrap();
        self.cookies(response)
    }

    fn cookies(&self, response: Response) -> String {
        assert_eq!(response.status(), 204);
        let values: Vec<_> = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|s| {
                let s = s.to_str().unwrap();
                assert!(s.contains("HttpOnly") && s.contains("SameSite=Strict"));
                assert_eq!(s.contains("; Secure"), self.origin.starts_with("https:"));
                s.split(';').next().unwrap()
            })
            .collect();
        assert_eq!(values.len(), 2);
        values.join("; ")
    }
}

#[tokio::test]
async fn certificate_pin_and_machine_are_required_and_revocation_ends_the_socket() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let profile = hub.get("ca.mobileconfig", "").await;
    assert_eq!(profile.status(), 200);
    assert_eq!(
        profile.headers()["content-type"],
        "application/x-apple-aspen-config"
    );
    let body = profile.text().await.unwrap();
    assert!(body.contains("com.apple.security.root"));
    assert!(!body.contains("PRIVATE KEY"));
    assert_eq!(hub.get("ca-qr.svg", "").await.status(), 401);
    assert_eq!(hub.get("ca-qr.svg", &admin).await.status(), 200);
    let status: Value = hub.get("session", &admin).await.json().await.unwrap();
    let pin = status["fingerprint"].as_str().unwrap();
    assert_eq!(pin.len(), 64);
    let ca = hub.get("ca.der", "").await.bytes().await.unwrap();
    let trusted = Client::builder()
        .no_proxy()
        .tls_certs_only([reqwest::Certificate::from_der(&ca).unwrap()])
        .build()
        .unwrap();
    assert_eq!(
        trusted
            .get(format!("{}/api/health", hub.origin))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    let addr = hub.origin.strip_prefix("https://").unwrap();
    let open = |identity: Option<(&[u8], &[u8])>| {
        let config = spil_pki::client_config(pin, identity).unwrap();
        async move {
            let peer = tokio::net::TcpStream::connect(addr).await.unwrap();
            tokio_rustls::TlsConnector::from(std::sync::Arc::new(config))
                .connect("localhost".try_into().unwrap(), peer)
                .await
                .unwrap()
        }
    };
    let url = format!("wss://{addr}/agent");
    let pair_url = format!("wss://{addr}/pair");
    assert!(client_async(&url, open(None).await).await.is_err());
    assert!(client_async(&pair_url, open(None).await).await.is_err());
    let options = json!({"name":"desk","scopes":["agent"],"profiles":[],"buttons":[]});
    let window: Value = hub
        .post("pair/open", &admin, options)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let code = window["pin"].as_str().unwrap();
    let key = spil_pki::AgentKey::generate().unwrap();
    let stream = open(None).await;
    let exporter = stream
        .get_ref()
        .1
        .export_keying_material([0; 32], b"EXPORTER-Spil-Pair-v1", None)
        .unwrap();
    let (client, offer) =
        spil_pair::Client::start(code, "desk", pin, &exporter, key.csr().unwrap()).unwrap();
    let (mut pair, _) = client_async(&pair_url, stream).await.unwrap();
    pair.send(Message::text(serde_json::to_string(&offer).unwrap()))
        .await
        .unwrap();
    let challenge = pair.next().await.unwrap().unwrap();
    let (confirm, proof) = client
        .respond(serde_json::from_slice(&challenge.into_data()).unwrap())
        .unwrap();
    pair.send(Message::text(serde_json::to_string(&proof).unwrap()))
        .await
        .unwrap();
    let grant = pair.next().await.unwrap().unwrap();
    let cert = confirm
        .finish(serde_json::from_slice(&grant.into_data()).unwrap())
        .unwrap();
    assert!(client_async(&pair_url, open(None).await).await.is_err());
    let key = key.to_der();
    let identity = Some((cert.as_slice(), key.as_slice()));
    let hello = |name: &str| {
        Message::text(json!({"jsonrpc":"2.0","id":1,"method":"session.hello","params":{
        "kind":name,"node_version":"test","protocol_version":1,"role":"agent","credential":{"type":"client_certificate"}
    }}).to_string())
    };
    let (mut wrong, _) = client_async(&url, open(identity).await).await.unwrap();
    wrong.send(hello("other")).await.unwrap();
    assert!(
        wrong
            .next()
            .await
            .unwrap()
            .unwrap()
            .to_text()
            .unwrap()
            .contains("\"error\"")
    );
    let (mut agent, _) = client_async(&url, open(identity).await).await.unwrap();
    agent.send(hello("desk")).await.unwrap();
    let welcome: Value =
        serde_json::from_slice(&agent.next().await.unwrap().unwrap().into_data()).unwrap();
    assert_eq!(welcome["result"]["scopes"], json!(["agent"]));
    assert!(
        agent
            .next()
            .await
            .unwrap()
            .unwrap()
            .to_text()
            .unwrap()
            .contains("state.snapshot")
    );
    let devices: Vec<Value> = hub.get("devices", &admin).await.json().await.unwrap();
    let desk = devices.iter().find(|d| d["name"] == "desk").unwrap();
    assert_eq!(desk["version"], "test");
    assert_eq!(
        hub.post("devices/revoke", &admin, json!({"id":desk["id"]}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert!(!matches!(
        tokio::time::timeout(Duration::from_secs(2), agent.next())
            .await
            .unwrap(),
        Some(Ok(Message::Text(_)))
    ));
    assert!(client_async(&url, open(identity).await).await.is_err());
}

#[tokio::test]
async fn permissions_follow_bindings_not_surface_supplied_ids() {
    let hub = Server::start(false).await;
    let url = format!("{}/ws", hub.origin.replace("http:", "ws:"));
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("origin", hub.origin.parse().unwrap());
    assert!(connect_async(request.clone()).await.is_err());
    let admin = hub.login().await;
    let options = json!({"name":"Remote","scopes":["surface:press"],"profiles":["studio"],"buttons":["camera"]});
    let window: Value = hub
        .post("pair/open", &admin, options)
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
    request
        .headers_mut()
        .insert("cookie", cookie.parse().unwrap());
    let (mut screen, _) = connect_async(request).await.unwrap();
    let hello = json!({"jsonrpc":"2.0","id":1,"method":"session.hello","params":{
        "kind":"web","role":"surface","protocol_version":1,"node_version":"test",
        "capabilities":{"surfaces":[{"kind":"web","id":"remote","display":{"type":"rich"},"grid":{"cols":2,"rows":1},"controls":[
            {"id":"camera","at":{"col":0,"row":0},"kind":"button"},
            {"id":"mic","at":{"col":1,"row":0},"kind":"button"}]}]}
    }});
    screen.send(Message::text(hello.to_string())).await.unwrap();
    let welcome: Value =
        serde_json::from_slice(&screen.next().await.unwrap().unwrap().into_data()).unwrap();
    let id = &welcome["result"]["node_id"];
    let snapshot = Message::text(
        json!({"jsonrpc":"2.0","id":2,"method":"state.snapshot","params":{"stream":"mock"}})
            .to_string(),
    );
    screen.send(snapshot.clone()).await.unwrap();
    let state: Value =
        serde_json::from_slice(&screen.next().await.unwrap().unwrap().into_data()).unwrap();
    assert_eq!(
        state["result"]["entries"],
        json!({"camera":{"status":"known","value":true}})
    );
    let render: Value =
        serde_json::from_slice(&screen.next().await.unwrap().unwrap().into_data()).unwrap();
    assert_eq!(render["params"]["controls"][0]["content"]["type"], "clear");
    assert_eq!(
        render["params"]["controls"][1]["content"]["label"],
        "Camera"
    );
    for kind in ["down", "up"] {
        screen
            .send(Message::text(
                json!({"jsonrpc":"2.0","method":"input.event","params":{
                    "surface":"remote","control":"camera","event":{"type":kind}
                }})
                .to_string(),
            ))
            .await
            .unwrap();
    }
    screen.send(snapshot).await.unwrap();
    let state: Value =
        serde_json::from_slice(&screen.next().await.unwrap().unwrap().into_data()).unwrap();
    assert_eq!(state["result"]["seq"], 0);
    screen.next().await.unwrap().unwrap();
    let change = json!({"id":id,"scopes":["surface:press"],"profiles":["pc"],"buttons":[]});
    assert_eq!(
        hub.post("devices/update", &admin, change)
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert!(!matches!(
        tokio::time::timeout(Duration::from_secs(2), screen.next())
            .await
            .unwrap(),
        Some(Ok(Message::Text(_)))
    ));
}

#[tokio::test]
async fn anonymous_pairing_and_login_are_never_available_on_a_demo_listener() {
    let router = app(AppState::open(":memory:").await.unwrap());
    for path in [
        "/api/login",
        "/api/pair/open",
        "/api/pair/browser",
        "/api/devices/revoke",
        "/api/refresh",
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::post(path)
                    .header("Content-Type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn pairing_windows_are_exclusive_and_attempts_are_bounded() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    let options = json!({"name":"Kitchen","scopes":["surface:press"],"profiles":[],"buttons":[]});
    let mut windows = Vec::new();
    for _ in 0..2 {
        let response = hub
            .post("pair/open", &admin, options.clone())
            .send()
            .await
            .unwrap();
        let window: Value = response.json().await.unwrap();
        let (token, pin) = window["url"]
            .as_str()
            .unwrap()
            .split_once("#pair=")
            .unwrap()
            .1
            .split_once("&fingerprint=")
            .unwrap();
        windows.push(json!({"token":token,"fingerprint":pin}));
    }
    for _ in 0..5 {
        assert_eq!(
            hub.post("pair/browser", "", windows[0].clone())
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
    }
    assert_eq!(
        hub.post("pair/browser", "", windows[1].clone())
            .send()
            .await
            .unwrap()
            .status(),
        429
    );
    let devices: Vec<Value> = hub.get("devices", &admin).await.json().await.unwrap();
    assert_eq!(devices.len(), 1);
}

#[tokio::test]
async fn authenticated_http_requires_explicit_csrf_proof_and_single_use_pairing() {
    let hub = Server::start(false).await;
    assert_eq!(hub.get("ca.mobileconfig", "").await.status(), 403);
    let status: Value = hub.get("session", "").await.json().await.unwrap();
    assert_eq!(status["insecure"], true);
    assert_eq!(status["secured"], true);
    assert_eq!(hub.get("devices", "").await.status(), 401);
    let password = json!({"password":PASSWORD});
    let unsafe_post = hub
        .client
        .post(format!("{}/api/login", hub.origin))
        .header("origin", &hub.origin)
        .json(&password)
        .send()
        .await
        .unwrap();
    assert_eq!(unsafe_post.status(), 403);
    assert_eq!(
        hub.post("login", "", password)
            .header("origin", "http://other.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let admin = hub.login().await;
    let mut options = json!({"name":"Kitchen","scopes":["admin"],"profiles":[],"buttons":[]});
    assert_eq!(
        hub.post("pair/open", &admin, options.clone())
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    options["scopes"] = json!(["surface:press"]);
    let result = hub.post("pair/open", &admin, options).send().await.unwrap();
    assert_eq!(result.status(), 200);
    let window: Value = result.json().await.unwrap();
    assert!(
        window["qr"]
            .as_str()
            .unwrap()
            .starts_with("data:image/svg+xml;base64,")
    );
    let url = url::Url::parse(window["url"].as_str().unwrap()).unwrap();
    assert!(url.query().is_none());
    let (token, pin) = url
        .fragment()
        .unwrap()
        .strip_prefix("pair=")
        .unwrap()
        .split_once("&fingerprint=")
        .unwrap();
    assert_eq!(pin, status["fingerprint"]);
    let pair = json!({"token":token,"fingerprint":pin});
    let cookie = hub.cookies(
        hub.post("pair/browser", "", pair.clone())
            .send()
            .await
            .unwrap(),
    );
    assert_eq!(
        hub.post("pair/browser", "", pair)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(hub.get("devices", &cookie).await.status(), 403);
    let session: Value = hub.get("session", &cookie).await.json().await.unwrap();
    assert_eq!(session["device"]["name"], "Kitchen");
    let refresh = hub.cookies(
        hub.post("refresh", &cookie, json!({}))
            .send()
            .await
            .unwrap(),
    );
    assert_ne!(refresh, cookie);
    let id = &session["device"]["id"];
    assert_eq!(
        hub.post("devices/revoke", &admin, json!({"id":id}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        hub.get("session", &refresh)
            .await
            .json::<Value>()
            .await
            .unwrap()["device"],
        Value::Null
    );
    assert_eq!(
        hub.post("refresh", &refresh, json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
}
