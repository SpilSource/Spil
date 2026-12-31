use serde::{Deserialize, Serialize};
use serde_json::Value;
use spil_protocol::{Scope, SecretString};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub scopes: Vec<Scope>,
    pub profiles: Vec<String>,
    pub buttons: Vec<String>,
    pub last_seen: i64,
    pub version: String,
    pub latency_ms: Option<u32>,
    pub cache_bytes: Option<u64>,
    pub revoked: bool,
}

#[derive(Debug, Default, Serialize, TS)]
pub struct SessionInfo {
    pub secured: bool,
    pub insecure: bool,
    pub device: Option<DeviceInfo>,
    pub fingerprint: String,
    pub passkeys: bool,
}

#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    pub password: SecretString,
}

#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct BrowserPair {
    pub token: SecretString,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PairOptions {
    pub name: String,
    pub scopes: Vec<Scope>,
    pub profiles: Vec<String>,
    pub buttons: Vec<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct SurfaceTokenInfo {
    pub id: String,
    pub token: SecretString,
    pub fingerprint: String,
}

#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct McpTokenRequest {
    pub name: String,
    pub scopes: Vec<Scope>,
}

#[derive(Serialize, TS)]
pub struct McpTokenInfo {
    pub id: String,
    pub token: String,
}

impl std::fmt::Debug for McpTokenInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpTokenInfo")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Serialize, TS)]
pub struct PairWindow {
    pub expires_at: i64,
    pub pin: Option<SecretString>,
    pub url: Option<SecretString>,
    pub qr: Option<SecretString>,
}

#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DeviceUpdate {
    pub id: String,
    pub scopes: Vec<Scope>,
    pub profiles: Vec<String>,
    pub buttons: Vec<String>,
}

#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct DeviceRevoke {
    pub id: String,
}

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct PasskeyStart {
    pub challenge_id: String,
    pub options: Value,
}

#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PasskeyFinish {
    pub challenge_id: String,
    pub credential: Value,
}

pub(crate) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    SessionInfo::export_all(cfg)?;
    LoginRequest::export_all(cfg)?;
    PairOptions::export_all(cfg)?;
    SurfaceTokenInfo::export_all(cfg)?;
    McpTokenRequest::export_all(cfg)?;
    McpTokenInfo::export_all(cfg)?;
    PairWindow::export_all(cfg)?;
    BrowserPair::export_all(cfg)?;
    DeviceUpdate::export_all(cfg)?;
    DeviceRevoke::export_all(cfg)?;
    PasskeyStart::export_all(cfg)?;
    PasskeyFinish::export_all(cfg)
}
