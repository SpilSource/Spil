use super::*;
use axum::http::{HeaderMap, header};
use spil_hub::HubSecurity;
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};

async fn database(hub: &Server) -> SqlitePool {
    SqlitePool::connect_with(
        SqliteConnectOptions::new().filename(hub._dir.path().join("spil.private/devices.db")),
    )
    .await
    .unwrap()
}

#[test]
fn browser_can_import_mcp_token_types() {
    let dir = tempfile::tempdir().unwrap();
    spil_hub::export_typescript(&ts_rs::Config::new().with_out_dir(dir.path())).unwrap();
    for name in ["McpTokenRequest", "McpTokenInfo"] {
        assert!(dir.path().join(format!("{name}.ts")).is_file(), "{name}");
    }
}

#[tokio::test]
async fn provisioning_requires_https_admin_and_browser_csrf() {
    let request = json!({"name":"Assistant","scopes":["mcp:read"]});
    for tls in [true, false] {
        let hub = Server::start(tls).await;
        let admin = hub.login().await;
        let issue = |cookie: &str| hub.post("mcp/token", cookie, request.clone()).send();
        if !tls {
            assert_eq!(issue(&admin).await.unwrap().status(), 403);
            let mcp = hub
                .client
                .post(format!("{}/mcp", hub.origin))
                .send()
                .await
                .unwrap();
            assert_eq!(mcp.status(), 403);
            continue;
        }
        assert_eq!(issue("").await.unwrap().status(), 401);
        let window: Value = hub
            .post(
                "pair/open",
                &admin,
                json!({"name":"Editor","scopes":["surface:press","surface:edit"],"profiles":[],"buttons":[]}),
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
        let editor = hub.cookies(
            hub.post("pair/browser", "", json!({"token":token,"fingerprint":pin}))
                .send()
                .await
                .unwrap(),
        );
        assert_eq!(issue(&editor).await.unwrap().status(), 403);
        let missing_csrf = hub
            .client
            .post(format!("{}/api/mcp/token", hub.origin))
            .header("cookie", &admin)
            .header("origin", &hub.origin)
            .json(&request)
            .send()
            .await
            .unwrap();
        assert_eq!(missing_csrf.status(), 403);
        let response = issue(&admin).await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["cache-control"], "no-store");
    }
}

#[tokio::test]
async fn bearer_and_proposal_checks_revalidate_persisted_devices() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let issue = async |path: &str, body| {
        hub.post(path, &admin, body)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let mcp = issue(
        "mcp/token",
        json!({"name":"Assistant","scopes":["mcp:edit"]}),
    )
    .await;
    let surface = issue(
        "surfaces/token",
        json!({"name":"Pad","scopes":["surface:press"],"profiles":[],"buttons":[]}),
    )
    .await;
    let security = HubSecurity::open(
        &hub._dir.path().join("spil.private"),
        &hub.origin,
        false,
        None,
        None,
    )
    .await
    .unwrap();
    let id = mcp["id"].as_str().unwrap();
    let token = mcp["token"].as_str().unwrap();
    let mut headers = HeaderMap::new();
    assert_eq!(security.mcp_device(&headers).await.unwrap_err(), 401);
    for bad in [
        format!("Bearer {}", surface["token"].as_str().unwrap()),
        format!("Basic {token}"),
        format!("Bearer {id}"),
    ] {
        headers.insert(header::AUTHORIZATION, bad.parse().unwrap());
        assert_eq!(security.mcp_device(&headers).await.unwrap_err(), 401);
    }
    assert!(
        security
            .mcp_active(surface["id"].as_str().unwrap())
            .await
            .is_err()
    );
    let auth: axum::http::HeaderValue = format!("Bearer {token}").parse().unwrap();
    headers.insert(header::AUTHORIZATION, auth.clone());
    assert_eq!(security.mcp_device(&headers).await.unwrap().id, id);
    assert_eq!(security.mcp_active(id).await.unwrap().id, id);
    headers.append(header::AUTHORIZATION, auth.clone());
    assert_eq!(security.mcp_device(&headers).await.unwrap_err(), 401);
    headers.insert(header::AUTHORIZATION, auth);
    assert_eq!(
        hub.post("devices/revoke", &admin, json!({"id":id}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(security.mcp_device(&headers).await.unwrap_err(), 401);
    assert_eq!(security.mcp_active(id).await.unwrap_err(), 401);
}

#[tokio::test]
async fn grants_only_explicit_mcp_scope_subsets_and_bounded_names() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let issue = |name: &str, scopes: Value| {
        hub.post("mcp/token", &admin, json!({"name":name,"scopes":scopes}))
            .send()
    };
    for name in [" ", "bad\nname", &"a".repeat(97)] {
        assert_eq!(
            issue(name, json!(["mcp:read"])).await.unwrap().status(),
            400
        );
    }
    for scopes in [
        json!([]),
        json!(["mcp:read", "mcp:edit", "mcp:read"]),
        json!(["mcp:read", "admin"]),
        json!(["mcp:execute", "surface:press"]),
        json!(["surface:edit"]),
        json!(["agent"]),
    ] {
        assert_eq!(issue("Assistant", scopes).await.unwrap().status(), 400);
    }
    for scopes in [
        json!(["mcp:read"]),
        json!(["mcp:execute"]),
        json!(["mcp:edit"]),
        json!(["mcp:execute", "mcp:read"]),
        json!(["mcp:edit", "mcp:read"]),
        json!(["mcp:execute", "mcp:edit"]),
        json!(["mcp:edit", "mcp:read", "mcp:execute"]),
    ] {
        let response = issue(&"a".repeat(96), scopes.clone()).await.unwrap();
        assert_eq!(response.status(), 200);
        let info: Value = response.json().await.unwrap();
        let devices: Vec<Value> = hub.get("devices", &admin).await.json().await.unwrap();
        let device = devices.iter().find(|d| d["id"] == info["id"]).unwrap();
        assert_eq!(device["scopes"], scopes);
        assert_eq!(device["profiles"], json!([]));
        assert_eq!(device["buttons"], json!([]));
    }
}

#[tokio::test]
async fn registration_is_atomic_digest_only_and_revocable_without_surface_access() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let db = database(&hub).await;
    let issue = || {
        hub.post(
            "mcp/token",
            &admin,
            json!({"name":"Assistant","scopes":["mcp:edit"]}),
        )
        .send()
    };
    sqlx::raw_sql(
        "CREATE TRIGGER reject_audit BEFORE INSERT ON audit
         BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
    )
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(issue().await.unwrap().status(), 500);
    let counts: (i64, i64) =
        sqlx::query_as("SELECT (SELECT count(*) FROM devices), (SELECT count(*) FROM mcp_tokens)")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(counts, (1, 0));
    sqlx::query("DROP TRIGGER reject_audit")
        .execute(&db)
        .await
        .unwrap();

    let info: Value = issue().await.unwrap().json().await.unwrap();
    let id = info["id"].as_str().unwrap();
    let token = info["token"].as_str().unwrap();
    assert_eq!(info.as_object().unwrap().len(), 2);
    let (digest, event): (String, String) = sqlx::query_as(
        "SELECT digest,event FROM mcp_tokens JOIN audit USING(device) WHERE device=?",
    )
    .bind(id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(digest, spil_pki::fingerprint(token.as_bytes()));
    assert_eq!(event, "mcp.issue");
    let devices = hub.get("devices", &admin).await.text().await.unwrap();
    assert!(!devices.contains(token) && !devices.contains(&digest));
    let asset = format!("{}/assets/sha256/{}", hub.origin, "a".repeat(64));
    let response = hub
        .client
        .get(asset)
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    for scopes in [json!(["surface:press"]), json!(["mcp:edit", "mcp:execute"])] {
        let update = json!({"id":id,"scopes":scopes,"profiles":[],"buttons":[]});
        assert_eq!(
            hub.post("devices/update", &admin, update)
                .send()
                .await
                .unwrap()
                .status(),
            400
        );
    }
    assert_eq!(
        hub.post("devices/revoke", &admin, json!({"id":id}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    let devices: Vec<Value> = hub.get("devices", &admin).await.json().await.unwrap();
    assert!(
        devices
            .iter()
            .any(|d| d["id"] == id && d["revoked"] == true)
    );
}
