//! Spil MCP endpoint.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use rmcp::handler::server::common::reject_cursor;
use rmcp::handler::server::tool::{parse_json_object, schema_for_type};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
    Tool as McpTool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use spil_model::button::Invoke;
use spil_model::config::Config;
use spil_model::id::{ButtonId, ProfileId};
use spil_protocol::Scope;
use spil_templates::TemplateRequest;

/// Authenticated by the hub on this HTTP request only.
#[derive(Debug, Clone)]
pub struct Principal {
    pub id: String,
    pub scopes: Vec<Scope>,
}

/// Hub operations. Edit calls must only produce plans for human approval.
pub trait Backend: Clone + Send + Sync + 'static {
    fn call(
        &self,
        principal: Principal,
        tool: Tool,
    ) -> impl Future<Output = Result<Value, String>> + Send;
}

struct Definition {
    name: &'static str,
    scope: Scope,
    describe: fn() -> McpTool,
    parse: fn(JsonObject) -> Result<Tool, ErrorData>,
}

// Each variant's argument struct drives both schema generation and decoding.
// The same declaration binds its public name and scope to the SDK descriptor.
macro_rules! tools {
    ($($variant:ident $( { $($(#[$attr:meta])* $key:ident: $ty:ty),+ } )?
        => $name:literal, $scope:ident, $description:literal;)+) => {
        #[derive(Debug)]
        pub enum Tool {
            $($variant $( { $($key: $ty),+ } )?,)+
        }

        impl Tool {
            pub fn name(&self) -> &'static str {
                match self { $(Self::$variant { .. } => $name,)+ }
            }

            pub fn scope(&self) -> Scope {
                match self { $(Self::$variant { .. } => Scope::$scope,)+ }
            }
        }

        const TOOLS: &[Definition] = &[$({
            #[derive(Deserialize, JsonSchema)]
            #[serde(deny_unknown_fields)]
            struct $variant { $($( $(#[$attr])* $key: $ty, )+)? }

            Definition {
                name: $name,
                scope: Scope::$scope,
                describe: || McpTool::new($name, $description, schema_for_type::<$variant>()),
                parse: |arguments| {
                    let $variant { $($($key),+)? } = parse_json_object(arguments)?;
                    Ok(Tool::$variant $( { $($key),+ } )?)
                },
            }
        },)+];
    };
}

tools! {
    GetSchema => "get_schema", McpRead, "Get the Spil configuration schema.";
    ListStateKeys { #[serde(default)] query: String, #[serde(default)] offset: usize }
        => "list_state_keys", McpRead, "Search available state keys.";
    GetState { key: String } => "get_state", McpRead, "Read the current value of a state key.";
    ListActions { #[serde(default)] query: String, #[serde(default)] offset: usize }
        => "list_actions", McpRead, "Search available connector actions.";
    ListButtons { #[serde(default)] query: String, #[serde(default)] offset: usize }
        => "list_buttons", McpRead, "Search configured buttons.";
    ListProfiles { #[serde(default)] query: String, #[serde(default)] offset: usize }
        => "list_profiles", McpRead, "Search configured profiles.";
    Press { profile: ProfileId, button: ButtonId }
        => "press", McpExecute, "Press a button in a profile.";
    RunAction { call: Invoke } => "run_action", McpExecute, "Run a connector action.";
    ProposeConfigChange { base: String, config: Config }
        => "propose_config_change", McpEdit, "Plan a configuration change against a base revision for human approval.";
    InstallTemplate { request: TemplateRequest }
        => "install_template", McpEdit, "Plan a template installation for human approval.";
}

#[derive(Clone)]
struct Server<B> {
    principal: Principal,
    backend: B,
}

impl<B> Server<B> {
    fn allowed(&self) -> impl Iterator<Item = &'static Definition> {
        TOOLS
            .iter()
            .filter(|tool| self.principal.scopes.contains(&tool.scope))
    }
}

impl<B: Backend> ServerHandler for Server<B> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("spil", env!("CARGO_PKG_VERSION")))
    }

    fn get_tool(&self, name: &str) -> Option<McpTool> {
        self.allowed()
            .find(|tool| tool.name == name)
            .map(|tool| (tool.describe)())
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let tools = self.allowed().map(|tool| (tool.describe)()).collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let definition = self
            .allowed()
            .find(|tool| tool.name == request.name)
            .ok_or_else(|| ErrorData::invalid_params("tool not found", None))?;
        let tool = (definition.parse)(request.arguments.unwrap_or_default())?;
        let result = match self.backend.call(self.principal.clone(), tool).await {
            Ok(value) => CallToolResult::structured(value),
            Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
        };
        Ok(result.into())
    }
}

/// Mount at the hub root, behind middleware that inserts a fresh [`Principal`].
/// Only non-browser MCP clients (no Origin header) are accepted.
pub fn router<B: Backend>(backend: B) -> Router {
    Router::new()
        .route("/mcp", post(serve::<B>))
        .with_state(backend)
}

async fn serve<B: Backend>(
    State(backend): State<B>,
    mut request: Request,
) -> Result<impl IntoResponse, StatusCode> {
    let principal = request
        .extensions_mut()
        .remove::<Principal>()
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let server = Server { principal, backend };
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        // The hub also serves LAN hostnames. Reject all browser origins.
        .disable_allowed_hosts()
        .enforce_origin_validation();
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Ok(service.handle(request).await)
}
