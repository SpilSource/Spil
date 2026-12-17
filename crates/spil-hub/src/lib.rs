//! The Spil hub: HTTP API, state and (later) config, routing and the MCP server.

pub mod api;
mod state;

use ts_rs::TS;

pub use state::AppState;

/// Builds the hub's HTTP application: the JSON API plus its OpenAPI document.
pub fn app(state: AppState) -> axum::Router {
    api::router()
        .with_oas_route(api::openapi(), api::OPENAPI_ROUTE)
        .with_state(state)
        .finish()
}

/// Writes TypeScript definitions of every hub DTO into the configured output directory.
pub fn export_typescript(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    api::HealthResponse::export_all(cfg)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;

    async fn get(path: &str) -> (StatusCode, Vec<u8>) {
        let response = app(AppState::default())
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
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
