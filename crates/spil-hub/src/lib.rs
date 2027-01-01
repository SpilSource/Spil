//! The Spil hub: HTTP API, surface sessions and authoritative deck state.

pub mod api;
mod audio;
mod config;
mod connectors;
mod deck;
mod layout;
mod pc;
mod security;
mod session;
pub(crate) mod sources;
mod state;
mod store;
#[cfg(feature = "embed-web")]
mod web;

use ts_rs::TS;

pub use audio::{AudioError, check_directories};
pub use deck::DeckError;
pub use pc::{PcBindings, PcError};
pub use security::{HubSecurity, SecurityError};
pub use state::{AppState, HubError};
pub use store::StoreError;

/// Builds the HTTP API, surface and agent sockets and optional embedded deck.
pub fn app(state: AppState) -> axum::Router {
    let api = api::router()
        .with_oas_route(api::openapi(), api::OPENAPI_ROUTE)
        .with_state(state.clone())
        .finish();
    let router = axum::Router::new()
        .route("/ws", axum::routing::get(session::upgrade))
        .route("/agent", axum::routing::get(pc::upgrade))
        .merge(security::routes())
        .merge(audio::routes())
        .merge(config::routes())
        .merge(connectors::routes())
        .merge(sources::routes())
        .with_state(state.clone())
        .merge(config::mcp::routes(state.clone()))
        .merge(api);
    #[cfg(feature = "embed-web")]
    let router = router.fallback(web::serve);
    router.layer(axum::middleware::from_fn_with_state(state, security::guard))
}

/// Writes TypeScript definitions of every hub DTO into the configured output directory.
pub fn export_typescript(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    api::HealthResponse::export_all(cfg)?;
    api::audio::export(cfg)?;
    config::export(cfg)?;
    connectors::export(cfg)?;
    security::updates::export(cfg)?;
    sources::export(cfg)?;
    api::devices::export(cfg)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;

    async fn get(path: &str) -> (StatusCode, Vec<u8>) {
        let response = app(AppState::open(":memory:").await.unwrap())
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, body)
    }

    #[tokio::test]
    #[cfg(feature = "embed-web")]
    async fn serves_the_built_deck_and_its_javascript() {
        let (status, html) = get("/").await;
        assert_eq!(status, StatusCode::OK);
        let html = String::from_utf8(html).unwrap();
        let script = html
            .split('"')
            .find(|s| s.starts_with("/assets/") && s.ends_with(".js"))
            .unwrap();
        let (status, bytes) = get(script).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!bytes.is_empty());
        assert_eq!(get("/assets/nonexistent.js").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn local_demo_declares_auth_mode_and_protects_embedded_pages() {
        let response = app(AppState::open(":memory:").await.unwrap())
            .oneshot(Request::get("/api/session").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert!(
            response.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("frame-ancestors 'none'")
        );
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::json!({
                "secured":false, "insecure":false, "device":null,"fingerprint":"","passkeys":false
            })
        );
    }

    #[tokio::test]
    async fn health_returns_ok_with_exact_json() {
        let (status, body) = get("/api/health").await;
        assert_eq!(status, StatusCode::OK);
        let expected = serde_json::json!({
            "status": "ok",
            "version": env!("CARGO_PKG_VERSION"),
            "protocol_version": 1,
        });
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            expected
        );
    }

    #[tokio::test]
    async fn openapi_spec_lists_health() {
        let (status, body) = get("/api/openapi.json").await;
        assert_eq!(status, StatusCode::OK);
        let spec: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(spec["paths"]["/api/health"]["get"].is_object(), "{spec}");
        assert_eq!(spec["info"]["title"], "Spil hub API");
    }

    #[tokio::test]
    async fn unknown_api_route_is_404() {
        let (status, _) = get("/api/nope").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[test]
    fn typescript_export_writes_health_response() {
        let dir = std::env::temp_dir().join(format!("spil-hub-ts-{}", std::process::id()));
        let cfg = ts_rs::Config::new().with_out_dir(&dir);
        export_typescript(&cfg).unwrap();
        let ts = std::fs::read_to_string(dir.join("HealthResponse.ts")).unwrap();
        assert!(ts.contains("export type HealthResponse"), "{ts}");
        assert!(ts.contains("status: string"), "{ts}");
        for name in [
            "AudioBoard",
            "AudioSegment",
            "AudioRoute",
            "AudioSettings",
            "SoundPad",
            "AudioTest",
            "AudioRemove",
            "SessionInfo",
            "DeviceInfo",
            "PairOptions",
            "PairWindow",
            "BrowserPair",
            "DeviceUpdate",
            "DeviceRevoke",
            "LoginRequest",
            "PasskeyStart",
            "PasskeyFinish",
        ] {
            assert!(dir.join(format!("{name}.ts")).is_file(), "missing {name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
