use rovo::prelude::*;
use rovo::schemars::JsonSchema;
use serde::Serialize;
use ts_rs::TS;

use crate::AppState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema, TS)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
    /// Newest wire-protocol version this hub speaks; it also accepts the one before.
    pub protocol_version: u32,
}

impl HealthResponse {
    #[must_use]
    pub fn current() -> Self {
        Self {
            status: "ok".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol_version: spil_protocol::PROTOCOL_VERSION.get(),
        }
    }
}

/// Report hub health.
///
/// Cheap liveness probe for load balancers, the CLI and the web UI.
///
/// # Responses
///
/// 200: Json<HealthResponse> - Hub is healthy
///
/// # Metadata
///
/// @tag health
/// @id health
#[rovo(state = AppState)]
pub async fn health() -> impl IntoApiResponse {
    Json(HealthResponse::current())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_response_reports_ok_and_package_version() {
        let response = HealthResponse::current();
        assert_eq!(response.status, "ok");
        assert_eq!(response.version, env!("CARGO_PKG_VERSION"));
    }
}
