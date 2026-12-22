use rovo::prelude::*;

use crate::AppState;

pub mod audio;
pub mod devices;
pub mod health;

pub use health::HealthResponse;

pub const OPENAPI_ROUTE: &str = "/api/openapi";

pub fn router() -> Router<AppState> {
    Router::<AppState>::new().route("/api/health", get(health::health))
}

pub fn openapi() -> OpenApi {
    let mut api = OpenApi::default();
    api.info.title = "Spil hub API".to_owned();
    api.info.version = env!("CARGO_PKG_VERSION").to_owned();
    api
}
