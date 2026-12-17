use anyhow::{Context, Result};
use reqwest::{Client, Url};
use serde::Deserialize;

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Health {
    pub(crate) status: String,
    pub(crate) version: String,
}

/// Joins `path` onto `base`, keeping any path prefix of `base` (hub behind a reverse proxy).
pub(crate) fn endpoint(base: &Url, path: &str) -> Result<Url> {
    let mut base = base.clone();
    if !base.path().ends_with('/') {
        let with_slash = format!("{}/", base.path());
        base.set_path(&with_slash);
    }
    base.join(path.trim_start_matches('/'))
        .with_context(|| format!("cannot build an endpoint for `{path}` from {base}"))
}

pub(crate) async fn fetch_health(client: &Client, base: &Url) -> Result<Health> {
    let url = endpoint(base, "/api/health")?;
    client
        .get(url.clone())
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .with_context(|| format!("GET {url} failed"))?
        .json()
        .await
        .with_context(|| format!("GET {url} returned an unexpected body"))
}

#[cfg(test)]
mod tests {
    use axum::{Json, Router, routing::get};

    use super::*;

    fn url(s: &str) -> Url {
        s.parse().unwrap()
    }

    #[test]
    fn joins_path_onto_bare_host() {
        assert_eq!(
            endpoint(&url("https://127.0.0.1:7420"), "/api/health")
                .unwrap()
                .as_str(),
            "https://127.0.0.1:7420/api/health"
        );
    }

    #[test]
    fn keeps_a_reverse_proxy_path_prefix() {
        for base in ["https://example.com/spil", "https://example.com/spil/"] {
            assert_eq!(
                endpoint(&url(base), "/api/health").unwrap().as_str(),
                "https://example.com/spil/api/health"
            );
        }
    }

    #[tokio::test]
    async fn fetches_health_from_a_live_server() {
        let app = Router::new().route(
            "/api/health",
            get(|| async { Json(serde_json::json!({ "status": "ok", "version": "9.9.9" })) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = url(&format!("http://{}", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, app).await });

        let health = fetch_health(&reqwest::Client::new(), &base).await.unwrap();
        assert_eq!(
            health,
            Health {
                status: "ok".into(),
                version: "9.9.9".into()
            }
        );
        server.abort();
    }

    #[tokio::test]
    async fn http_errors_are_reported() {
        let app = Router::new();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = url(&format!("http://{}", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, app).await });

        assert!(fetch_health(&reqwest::Client::new(), &base).await.is_err());
        server.abort();
    }

    #[tokio::test]
    async fn an_error_status_fails_even_with_a_health_shaped_body() {
        let app = Router::new().route(
            "/api/health",
            get(|| async {
                (
                    axum::http::StatusCode::SERVICE_UNAVAILABLE,
                    Json(serde_json::json!({ "status": "ok", "version": "9.9.9" })),
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = url(&format!("http://{}", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, app).await });

        assert!(fetch_health(&reqwest::Client::new(), &base).await.is_err());
        server.abort();
    }
}
