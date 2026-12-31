use super::*;
use reqwest::RequestBuilder;

async fn token(hub: &Server, cookie: &str, scopes: &[&str]) -> Value {
    let response = hub
        .post(
            "mcp/token",
            cookie,
            json!({"name":"assistant","scopes":scopes}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

fn rpc(hub: &Server, bearer: &str, method: &str, params: Value) -> RequestBuilder {
    hub.client
        .post(format!("{}/mcp", hub.origin))
        .bearer_auth(bearer)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-11-25")
        .json(&json!({"jsonrpc":"2.0","id":9,"method":method,"params":params}))
}

async fn response(request: RequestBuilder) -> Value {
    let result = request.send().await.unwrap();
    assert_eq!(result.status(), 200);
    let body = result.text().await.unwrap();
    let text = body
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .find(|line| line.contains("jsonrpc"))
        .unwrap_or(&body);
    serde_json::from_str(text).unwrap()
}

async fn call(hub: &Server, bearer: &str, name: &str, args: Value) -> Value {
    let value = response(rpc(
        hub,
        bearer,
        "tools/call",
        json!({"name":name,"arguments":args}),
    ))
    .await;
    assert!(value.get("error").is_none(), "{value}");
    let result = &value["result"];
    assert_ne!(result["isError"], true, "{value}");
    if let Some(data) = result.get("structuredContent") {
        data.clone()
    } else {
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}

#[tokio::test]
async fn reads_and_actions_are_scoped_and_audited() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let read = token(&hub, &admin, &["mcp:read"]).await;
    let bearer = read["token"].as_str().unwrap();
    let list = response(rpc(&hub, bearer, "tools/list", json!({}))).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 6);
    assert!(tools.iter().all(|tool| tool["name"] != "press"));
    let state = || call(&hub, bearer, "get_state", json!({"key":"mock.mic"}));
    let before = state().await;
    assert_eq!(before["state"]["value"], false);
    for (name, query) in [("list_actions", "toggle"), ("list_state_keys", "mock.mic")] {
        let rows = call(&hub, bearer, name, json!({"query":query})).await;
        assert_eq!(rows["total"], 1);
    }
    let action = json!({"call":{"connector":"mock","action":"toggle","params":{"key":"mic"}}});
    let denied = response(rpc(
        &hub,
        bearer,
        "tools/call",
        json!({"name":"run_action","arguments":action}),
    ))
    .await;
    assert!(denied.get("error").is_some() || denied["result"]["isError"] == true);
    assert_eq!(state().await, before);
    let execute = token(&hub, &admin, &["mcp:execute"]).await;
    let execute_token = execute["token"].as_str().unwrap();
    call(&hub, execute_token, "run_action", action).await;
    assert_ne!(state().await, before);
    let db = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(hub._dir.path().join("spil.private/devices.db"))
            .read_only(true),
    )
    .await
    .unwrap();
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit WHERE event='mcp.ok:run_action' AND device=?",
    )
    .bind(execute["id"].as_str().unwrap())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(count, 1);
    assert_eq!(
        hub.post("devices/revoke", &admin, json!({"id":execute["id"]}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        rpc(&hub, execute_token, "tools/list", json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
}

#[tokio::test]
async fn rejection_and_revocation_cancel_reviews_and_cannot_replay() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let edit = token(&hub, &admin, &["mcp:edit"]).await;
    let bearer = edit["token"].as_str().unwrap();
    let view = || async {
        hub.get("config", &admin)
            .await
            .json::<Value>()
            .await
            .unwrap()
    };
    let base = view().await["revision"].clone();
    for accept in [false, true] {
        let proposal = call(
            &hub,
            bearer,
            "propose_config_change",
            json!({
                "base":base,"config":{"buttons":{"extra":{"id":"extra","label":"A"}}}
            }),
        )
        .await;
        assert!(proposal.get("token").is_none());
        let list: Value = hub.get("mcp/proposals", &admin).await.json().await.unwrap();
        let decision = json!({"id":proposal["id"],"token":list[0]["plan"]["token"],"accept":accept,"approved":[]});
        if accept {
            assert_eq!(
                hub.post("devices/revoke", &admin, json!({"id":edit["id"]}))
                    .send()
                    .await
                    .unwrap()
                    .status(),
                204
            );
        }
        let decide = || hub.post("mcp/decide", &admin, decision.clone()).send();
        assert_eq!(
            decide().await.unwrap().status(),
            if accept { 401 } else { 204 }
        );
        assert_eq!(decide().await.unwrap().status(), 409);
        assert_eq!(view().await["revision"], base);
    }
}

#[tokio::test]
async fn proposals_are_human_only_bound_to_the_review_and_consumed_once() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let edit = token(&hub, &admin, &["mcp:edit"]).await;
    let bearer = edit["token"].as_str().unwrap();
    let view = || async {
        hub.get("config", &admin)
            .await
            .json::<Value>()
            .await
            .unwrap()
    };
    let base = view().await["revision"].clone();
    let config = json!({
        "buttons":{"light":{"id":"light","label":"Lamp","actions":[{"connector":"mock","action":"toggle","params":{"key":"lamp"}}]}},
        "pages":{"main":{"id":"main","placements":[{"button":"light","at":{"col":0,"row":0}}]}},
        "profiles":{"desk":{"id":"desk","home":"main"}}
    });
    let proposal = call(
        &hub,
        bearer,
        "propose_config_change",
        json!({"base":base,"config":config}),
    )
    .await;
    assert_eq!(view().await["revision"], base);
    let pending: Value = hub.get("mcp/proposals", &admin).await.json().await.unwrap();
    assert_eq!(pending[0]["id"], proposal["id"]);
    assert_eq!(pending[0]["effects"][0]["changed"], true);
    let mut decision = json!({"id":proposal["id"],"token":pending[0]["plan"]["token"],"accept":true,"approved":[]});
    let decide = |body: Value| hub.post("mcp/decide", &admin, body).send();
    assert_eq!(decide(decision.clone()).await.unwrap().status(), 403);
    decision["approved"] = json!([0, 0]);
    assert_eq!(decide(decision.clone()).await.unwrap().status(), 403);
    assert_eq!(view().await["revision"], base);
    decision["approved"] = json!([0]);
    assert_eq!(
        hub.post("mcp/decide", "", decision.clone())
            .bearer_auth(bearer)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(decide(decision.clone()).await.unwrap().status(), 204);
    assert_eq!(view().await["config"], config);
    assert_eq!(decide(decision).await.unwrap().status(), 409);
    let both = token(&hub, &admin, &["mcp:read", "mcp:execute"]).await;
    let key = both["token"].as_str().unwrap();
    let state = || call(&hub, key, "get_state", json!({"key":"mock.lamp"}));
    assert_eq!(state().await["state"]["value"], false);
    call(
        &hub,
        key,
        "press",
        json!({"profile":"desk","button":"light"}),
    )
    .await;
    assert_eq!(state().await["state"]["value"], true);
    for tool in ["list_buttons", "list_profiles"] {
        assert_eq!(call(&hub, key, tool, json!({})).await["total"], 1);
    }
    let schema = call(&hub, key, "get_schema", json!({})).await;
    assert_eq!(schema["base"], view().await["revision"]);
    assert!(schema["schema"]["properties"]["buttons"].is_object());
}
