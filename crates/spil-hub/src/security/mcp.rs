use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use spil_protocol::Scope;

use super::{
    HttpResult, HubSecurity,
    devices::{McpLookup, TokenKind, valid_name},
};
use crate::{
    AppState,
    api::devices::{DeviceInfo, McpTokenInfo, McpTokenRequest, PairOptions},
};

pub(super) fn valid_scopes(scopes: &[Scope]) -> bool {
    (1..=3).contains(&scopes.len())
        && scopes.iter().enumerate().all(|(i, scope)| {
            matches!(scope, Scope::McpRead | Scope::McpExecute | Scope::McpEdit)
                && !scopes[..i].contains(scope)
        })
}

pub(super) async fn issue(
    State(hub): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<McpTokenRequest>,
) -> HttpResult<Json<McpTokenInfo>> {
    let security = hub.security()?;
    if security.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    security.admin(&headers).await?;
    if !valid_name(&request.name) || !valid_scopes(&request.scopes) {
        return Err(StatusCode::BAD_REQUEST);
    }
    security.limit("mcp.issue", 12).await?;
    let options = PairOptions {
        name: request.name,
        scopes: request.scopes,
        profiles: vec![],
        buttons: vec![],
    };
    let (id, token) = security
        .devices
        .issue_token(options, TokenKind::Mcp)
        .await?;
    Ok(Json(McpTokenInfo { id, token }))
}

impl HubSecurity {
    pub(super) fn mcp_transport(&self, headers: &HeaderMap) -> bool {
        !self.insecure
            && !headers.contains_key(header::ORIGIN)
            && !headers.contains_key(header::COOKIE)
    }

    /// Authenticate one MCP request. Tool handlers must check their own scope.
    pub async fn mcp_device(&self, headers: &HeaderMap) -> HttpResult<DeviceInfo> {
        if !self.mcp_transport(headers) {
            return Err(StatusCode::FORBIDDEN);
        }
        let mut auth = headers.get_all(header::AUTHORIZATION).iter();
        let (scheme, token) = auth
            .next()
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let token = token.trim_start_matches(' ');
        if auth.next().is_some() || !scheme.eq_ignore_ascii_case("Bearer") || token.len() != 43 {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let digest = spil_pki::fingerprint(token.as_bytes());
        self.devices.mcp(McpLookup::Digest(&digest)).await
    }

    /// Recheck a pending proposal's originating device without retaining its bearer.
    pub async fn mcp_active(&self, id: &str) -> HttpResult<DeviceInfo> {
        if self.insecure {
            return Err(StatusCode::FORBIDDEN);
        }
        self.devices.mcp(McpLookup::Device(id)).await
    }
}
