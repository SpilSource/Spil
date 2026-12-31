use super::*;
use axum::body::Body;

async fn security(dir: &Path) -> HubSecurity {
    HubSecurity::open(
        dir,
        "https://spil.test:7420",
        false,
        None,
        Some(SecretString::new("correct horse battery staple")),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn only_mcp_post_on_the_configured_tls_authority_bypasses_browser_csrf() {
    let dir = tempfile::tempdir().unwrap();
    let security = security(dir.path()).await;
    let peer = TlsPeer {
        fingerprint: None,
        exporter: [0; 32],
    };
    let host = "spil.test:7420";
    let post = || {
        Request::post("/mcp")
            .header(header::HOST, host)
            .extension(peer.clone())
    };
    let allowed =
        |req: axum::http::request::Builder| security.allowed(&req.body(Body::empty()).unwrap());
    assert!(allowed(post()));
    assert!(allowed(
        Request::post("https://spil.test:7420/mcp").extension(peer.clone())
    ));
    assert!(!allowed(Request::post("/mcp").header(header::HOST, host)));
    assert!(!allowed(post().header(header::COOKIE, "")));
    assert!(!allowed(
        post()
            .header(header::ORIGIN, &security.origin)
            .header("x-spil-csrf", "1")
    ));
    assert!(!allowed(post().header(header::HOST, "other.test")));
    assert!(!allowed(post().uri("https://other.test/mcp")));
    assert!(!allowed(post().method(Method::GET)));
    assert!(!allowed(post().uri("/mcp/")));
    assert!(!allowed(post().uri("/api/mcp/token")));
    assert!(!allowed(
        Request::post("/mcp")
            .header(header::HOST, "other.test")
            .extension(peer)
    ));
}
