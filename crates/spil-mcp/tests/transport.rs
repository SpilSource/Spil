#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use spil_mcp::{Backend, Principal, Tool, router};
use spil_protocol::Scope::{self, Admin, McpEdit, McpExecute, McpRead};
use tower::ServiceExt;

#[derive(Default, Clone)]
struct Recorder(Arc<Mutex<Vec<Tool>>>);

impl Backend for Recorder {
    async fn call(&self, principal: Principal, tool: Tool) -> Result<Value, String> {
        assert!(principal.scopes.contains(&tool.scope()));
        let name = tool.name();
        self.0.lock().unwrap().push(tool);
        if name == "get_state" {
            return Err("unknown key".into());
        }
        Ok(json!({"actor": principal.id, "tool": name}))
    }
}

fn post(method: &str, params: Value) -> Request<Body> {
    Request::post("/mcp")
        .header("host", "spil.local")
        .header("accept", "application/json, text/event-stream")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0", "id": 42, "method": method, "params": params
            })
            .to_string(),
        ))
        .unwrap()
}

async fn rpc(app: &Router, id: &str, scopes: &[Scope], method: &str, params: Value) -> Value {
    let mut request = post(method, params);
    request.extensions_mut().insert(Principal {
        id: id.into(),
        scopes: scopes.to_vec(),
    });
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!response.headers().contains_key("mcp-session-id"));
    let bytes = to_bytes(response.into_body(), 2_000_000).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["id"], 42);
    body
}

#[tokio::test]
async fn only_exact_post_and_no_session_authority() {
    let app = router(Recorder::default());
    let init = json!({
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "integration", "version": "1"}
    });
    let missing = app
        .clone()
        .oneshot(post("initialize", init.clone()))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
    let response = rpc(&app, "reader", &[McpRead], "initialize", init).await;
    assert!(response["result"]["capabilities"]["tools"].is_object());

    let mut forged = post("tools/list", json!({}));
    forged
        .headers_mut()
        .insert("mcp-session-id", "forged".parse().unwrap());
    assert_eq!(
        app.clone().oneshot(forged).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let get = Request::get("/mcp").body(Body::empty()).unwrap();
    assert_eq!(
        app.clone().oneshot(get).await.unwrap().status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    let slash = Request::post("/mcp/").body(Body::empty()).unwrap();
    assert_eq!(
        app.oneshot(slash).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn middleware_identity_works_for_notifications_but_browser_origins_are_rejected() {
    let app = router(Recorder::default()).layer(axum::Extension(Principal {
        id: "reader".into(),
        scopes: vec![McpRead],
    }));
    let mut notification = post("notifications/initialized", json!({}));
    *notification.body_mut() =
        Body::from(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    assert_eq!(
        app.clone().oneshot(notification).await.unwrap().status(),
        StatusCode::ACCEPTED
    );
    let mut browser = post("tools/list", json!({}));
    browser
        .headers_mut()
        .insert("origin", "https://other.example".parse().unwrap());
    assert_eq!(
        app.oneshot(browser).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn lists_only_granted_tools_with_canonical_schemas() {
    let app = router(Recorder::default());
    for (scopes, mut expected) in [
        (vec![Admin], vec![]),
        (
            vec![McpRead],
            vec![
                "get_schema",
                "get_state",
                "list_actions",
                "list_buttons",
                "list_profiles",
                "list_state_keys",
            ],
        ),
        (vec![McpExecute], vec!["press", "run_action"]),
        (
            vec![McpEdit],
            vec!["install_template", "propose_config_change"],
        ),
    ] {
        let response = rpc(&app, "client", &scopes, "tools/list", json!({})).await;
        let tools = response["result"]["tools"].as_array().unwrap();
        let mut names = Vec::new();
        for item in tools {
            let name = item["name"].as_str().unwrap();
            names.push(name);
            let schema = &item["inputSchema"];
            assert_eq!(schema["type"], "object");
            assert_eq!(schema["additionalProperties"], false);
            match name {
                "press" => assert_eq!(
                    schema["$defs"]["ButtonId"]["pattern"],
                    spil_model::id::ID_PATTERN
                ),
                "run_action" => {
                    assert!(schema["$defs"]["Invoke"]["properties"]["connector"].is_object())
                }
                "propose_config_change" => {
                    assert!(schema["$defs"]["Config"]["properties"]["profiles"].is_object())
                }
                "install_template" => assert!(schema["$defs"]["TemplateRequest"].is_object()),
                _ => {}
            }
        }
        names.sort_unstable();
        expected.sort_unstable();
        assert_eq!(names, expected);
    }
}

#[tokio::test]
async fn rejects_ungranted_unknown_or_invalid_calls_before_backend() {
    let recorder = Recorder::default();
    let app = router(recorder.clone());
    for (scope, name, arguments) in [
        (McpRead, "press", json!({"profile":"desk","button":"mute"})),
        (
            McpExecute,
            "propose_config_change",
            json!({"base":"rev","config":{}}),
        ),
        (McpEdit, "get_schema", json!({})),
        (McpEdit, "apply", json!({})),
        (
            McpExecute,
            "press",
            json!({"profile":"INVALID","button":"mute"}),
        ),
        (McpRead, "list_profiles", json!({"offset":-1})),
        (McpRead, "get_schema", json!({"extra":true})),
        (
            McpEdit,
            "propose_config_change",
            json!({"base":"rev","config":{"unknown":true}}),
        ),
    ] {
        let params = json!({"name":name, "arguments":arguments});
        let response = rpc(&app, "client", &[scope], "tools/call", params).await;
        assert!(response["error"].is_object(), "{response}");
    }
    assert!(recorder.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn forwards_current_principal_and_typed_arguments_and_reports_tool_errors() {
    let recorder = Recorder::default();
    let app = router(recorder.clone());
    for (actor, scope, name, arguments) in [
        ("alice", McpRead, "list_profiles", json!({})),
        (
            "alice",
            McpRead,
            "list_state_keys",
            json!({"query":"obs","offset":4}),
        ),
        (
            "bob",
            McpExecute,
            "press",
            json!({"profile":"desk","button":"mute"}),
        ),
        (
            "bob",
            McpExecute,
            "run_action",
            json!({"call":{"connector":"obs","action":"mute"}}),
        ),
        (
            "carol",
            McpEdit,
            "propose_config_change",
            json!({"base":"rev","config":{}}),
        ),
    ] {
        let params = json!({"name":name,"arguments":arguments});
        let response = rpc(&app, actor, &[scope], "tools/call", params).await;
        assert_eq!(
            response["result"]["structuredContent"],
            json!({"actor":actor,"tool":name})
        );
    }
    let params = json!({"name":"get_state","arguments":{"key":"missing"}});
    let response = rpc(&app, "alice", &[McpRead], "tools/call", params).await;
    assert_eq!(response["result"]["isError"], true);
    assert_eq!(response["result"]["content"][0]["text"], "unknown key");
    let calls = recorder.0.lock().unwrap();
    assert!(matches!(&calls[0], Tool::ListProfiles { query, offset: 0 } if query.is_empty()));
    assert!(matches!(&calls[1], Tool::ListStateKeys { query, offset: 4 } if query == "obs"));
    assert!(
        matches!(&calls[2], Tool::Press { profile, button } if profile.as_str() == "desk" && button.as_str() == "mute")
    );
    assert!(matches!(&calls[3], Tool::RunAction { call } if call.connector.as_str() == "obs"));
    assert!(matches!(&calls[4], Tool::ProposeConfigChange { base, .. } if base == "rev"));
}
