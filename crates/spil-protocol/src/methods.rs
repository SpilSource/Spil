//! The typed method catalogue: every JSON-RPC method name with its params and result types.

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::action::{ActionAck, ActionInvoke, ActionLifecycle};
use crate::capabilities::{CatalogPage, CatalogQuery};
use crate::handshake::{Hello, Welcome};
use crate::ids::StreamId;
use crate::input::InputEvent;
use crate::jsonrpc::{ErrorObject, Notification, Request, RequestId, Response, ResponsePayload};
use crate::render::RenderDiff;
use crate::stream::{StateDelta, StateSnapshot};
use crate::surface::SurfaceDecl;

/// A request/response method.
pub trait RpcMethod {
    const NAME: &'static str;
    type Params: Serialize + DeserializeOwned + TS + 'static;
    type Result: Serialize + DeserializeOwned + TS + 'static;
}

/// A fire-and-forget method.
pub trait RpcNotification {
    const NAME: &'static str;
    type Params: Serialize + DeserializeOwned + TS + 'static;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct SnapshotRequest {
    pub stream: StreamId,
}

/// Presentation metadata only. Positions refer to row-major page cells followed by the dock.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct LayoutInfo {
    pub profile: String,
    pub profiles: Vec<String>,
    pub page: String,
    pub title: String,
    pub pending: Option<String>,
    pub pinned: bool,
    pub auto: bool,
    pub defer: bool,
    pub cols: u16,
    pub rows: u16,
    pub dock_cols: u16,
    pub dock_rows: u16,
    pub can_back: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum LayoutSelect {
    Pin { profile: Option<String> },
    Settings { auto: bool, defer: bool },
    Home,
    Back,
}

/// A connector-defined event, forwarded to subscribers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ConnectorEvent {
    /// Event id as declared in the connector's capabilities.
    pub event: String,
    pub payload: Value,
}

macro_rules! method {
    ($marker:ident, $name:literal, $params:ty => $result:ty) => {
        #[doc = concat!("`", $name, "`")]
        #[derive(Debug, Clone, Copy)]
        pub struct $marker;

        impl RpcMethod for $marker {
            const NAME: &'static str = $name;
            type Params = $params;
            type Result = $result;
        }
    };
}

macro_rules! notification {
    ($marker:ident, $name:literal, $params:ty) => {
        #[doc = concat!("`", $name, "`")]
        #[derive(Debug, Clone, Copy)]
        pub struct $marker;

        impl RpcNotification for $marker {
            const NAME: &'static str = $name;
            type Params = $params;
        }
    };
}

method!(SessionHello, "session.hello", Hello => Welcome);
method!(StateSnapshotMethod, "state.snapshot", SnapshotRequest => StateSnapshot);
notification!(StateDeltaNotification, "state.delta", StateDelta);
method!(ActionInvokeMethod, "action.invoke", ActionInvoke => ActionAck);
notification!(
    ActionLifecycleNotification,
    "action.lifecycle",
    ActionLifecycle
);
notification!(InputEventNotification, "input.event", InputEvent);
notification!(RenderDiffNotification, "render.diff", RenderDiff);
notification!(EventEmit, "event.emit", ConnectorEvent);
method!(CatalogSearch, "catalog.search", CatalogQuery => CatalogPage);
notification!(SurfaceUpdate, "surface.update", SurfaceDecl);
notification!(LayoutChanged, "layout.changed", LayoutInfo);
notification!(LayoutSelection, "layout.select", LayoutSelect);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodKind {
    Request,
    Notification,
}

/// Which way a method may travel. "Client" is any node that connects to the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    ClientToHub,
    HubToClient,
    Bidirectional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MethodInfo {
    pub name: &'static str,
    pub kind: MethodKind,
    pub direction: Direction,
}

const fn request_info<M: RpcMethod>(direction: Direction) -> MethodInfo {
    MethodInfo {
        name: M::NAME,
        kind: MethodKind::Request,
        direction,
    }
}

const fn notification_info<N: RpcNotification>(direction: Direction) -> MethodInfo {
    MethodInfo {
        name: N::NAME,
        kind: MethodKind::Notification,
        direction,
    }
}

pub const METHODS: &[MethodInfo] = &[
    request_info::<SessionHello>(Direction::ClientToHub),
    request_info::<StateSnapshotMethod>(Direction::Bidirectional),
    notification_info::<StateDeltaNotification>(Direction::Bidirectional),
    request_info::<ActionInvokeMethod>(Direction::Bidirectional),
    notification_info::<ActionLifecycleNotification>(Direction::Bidirectional),
    notification_info::<InputEventNotification>(Direction::ClientToHub),
    notification_info::<RenderDiffNotification>(Direction::HubToClient),
    notification_info::<EventEmit>(Direction::ClientToHub),
    request_info::<CatalogSearch>(Direction::Bidirectional),
    notification_info::<SurfaceUpdate>(Direction::ClientToHub),
    notification_info::<LayoutChanged>(Direction::HubToClient),
    notification_info::<LayoutSelection>(Direction::ClientToHub),
];

pub fn lookup(name: &str) -> Option<&'static MethodInfo> {
    METHODS.iter().find(|m| m.name == name)
}

/// Builds a request envelope for method `M`.
pub fn request<M: RpcMethod>(
    id: RequestId,
    params: &M::Params,
) -> Result<Request, serde_json::Error> {
    Ok(Request::new(
        id,
        M::NAME,
        Some(serde_json::to_value(params)?),
    ))
}

/// Builds a notification envelope for `N`.
pub fn notification<N: RpcNotification>(
    params: &N::Params,
) -> Result<Notification, serde_json::Error> {
    Ok(Notification::new(
        N::NAME,
        Some(serde_json::to_value(params)?),
    ))
}

/// Builds the success response to a request for method `M`.
pub fn respond<M: RpcMethod>(
    id: RequestId,
    result: &M::Result,
) -> Result<Response, serde_json::Error> {
    Ok(Response::success(id, serde_json::to_value(result)?))
}

/// Parses envelope params into `P`. Missing params parse as JSON `null`.
/// Failures carry code -32602.
pub fn parse_params<P: DeserializeOwned>(params: Option<&Value>) -> Result<P, ErrorObject> {
    let value = params.unwrap_or(&Value::Null);
    P::deserialize(value).map_err(|e| ErrorObject::invalid_params(e.to_string()))
}

pub fn request_params<M: RpcMethod>(req: &Request) -> Result<M::Params, ErrorObject> {
    parse_params(req.params.as_ref())
}

pub fn notification_params<N: RpcNotification>(n: &Notification) -> Result<N::Params, ErrorObject> {
    parse_params(n.params.as_ref())
}

/// Parses a response to a request for method `M` into its typed result.
///
/// A remote error is returned as-is; a result that does not match `M::Result` becomes
/// an internal error, since the peer broke the contract.
pub fn response_result<M: RpcMethod>(response: &Response) -> Result<M::Result, ErrorObject> {
    match &response.payload {
        ResponsePayload::Error(e) => Err(e.clone()),
        ResponsePayload::Result(v) => M::Result::deserialize(v)
            .map_err(|e| ErrorObject::internal(format!("malformed `{}` result: {e}", M::NAME))),
    }
}

/// TypeScript signature pieces for one method, used by codegen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodTs {
    pub name: &'static str,
    pub kind: MethodKind,
    pub params_ts: String,
    pub result_ts: Option<String>,
}

fn request_ts<M: RpcMethod>(cfg: &ts_rs::Config) -> MethodTs {
    MethodTs {
        name: M::NAME,
        kind: MethodKind::Request,
        params_ts: <M::Params as TS>::name(cfg),
        result_ts: Some(<M::Result as TS>::name(cfg)),
    }
}

fn notification_ts<N: RpcNotification>(cfg: &ts_rs::Config) -> MethodTs {
    MethodTs {
        name: N::NAME,
        kind: MethodKind::Notification,
        params_ts: <N::Params as TS>::name(cfg),
        result_ts: None,
    }
}

/// One entry per [`METHODS`] item, in the same order.
pub fn method_ts_signatures(cfg: &ts_rs::Config) -> Vec<MethodTs> {
    vec![
        request_ts::<SessionHello>(cfg),
        request_ts::<StateSnapshotMethod>(cfg),
        notification_ts::<StateDeltaNotification>(cfg),
        request_ts::<ActionInvokeMethod>(cfg),
        notification_ts::<ActionLifecycleNotification>(cfg),
        notification_ts::<InputEventNotification>(cfg),
        notification_ts::<RenderDiffNotification>(cfg),
        notification_ts::<EventEmit>(cfg),
        request_ts::<CatalogSearch>(cfg),
        notification_ts::<SurfaceUpdate>(cfg),
        notification_ts::<LayoutChanged>(cfg),
        notification_ts::<LayoutSelection>(cfg),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonrpc::code;
    use crate::version::PROTOCOL_VERSION;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn method_names_are_final_and_unique() {
        let names: Vec<_> = METHODS.iter().map(|m| m.name).collect();
        assert_eq!(
            names,
            [
                "session.hello",
                "state.snapshot",
                "state.delta",
                "action.invoke",
                "action.lifecycle",
                "input.event",
                "render.diff",
                "event.emit",
                "catalog.search",
                "surface.update",
                "layout.changed",
                "layout.select",
            ]
        );
        assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len());
    }

    #[test]
    fn registry_kinds_match_trait_impls() {
        assert_eq!(
            lookup(ActionInvokeMethod::NAME).map(|m| m.kind),
            Some(MethodKind::Request)
        );
        assert_eq!(
            lookup(<ActionLifecycleNotification as RpcNotification>::NAME).map(|m| m.kind),
            Some(MethodKind::Notification)
        );
        assert_eq!(lookup("nope"), None);
    }

    #[test]
    fn ts_signatures_follow_registry_order_and_kinds() {
        let sigs = method_ts_signatures(&ts_rs::Config::new().with_large_int("number"));
        assert_eq!(sigs.len(), METHODS.len());
        for (sig, info) in sigs.iter().zip(METHODS) {
            assert_eq!(sig.name, info.name);
            assert_eq!(sig.kind, info.kind);
            assert_eq!(
                sig.result_ts.is_some(),
                info.kind == MethodKind::Request,
                "{}",
                sig.name
            );
        }
        let hello = &sigs[0];
        assert_eq!(
            (hello.params_ts.as_str(), hello.result_ts.as_deref()),
            ("Hello", Some("Welcome"))
        );
        let ack = sigs.iter().find(|s| s.name == "action.invoke").unwrap();
        assert_eq!(ack.result_ts.as_deref(), Some("ActionAck"));
    }

    #[test]
    fn typed_request_round_trips_through_envelope() {
        let params = SnapshotRequest {
            stream: "obs".into(),
        };
        let req = request::<StateSnapshotMethod>(RequestId::Number(1), &params).unwrap();
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({"jsonrpc": "2.0", "id": 1, "method": "state.snapshot", "params": {"stream": "obs"}})
        );
        assert_eq!(request_params::<StateSnapshotMethod>(&req).unwrap(), params);
    }

    #[test]
    fn invalid_params_yield_minus_32602() {
        let req = Request::new(
            RequestId::Number(1),
            "state.snapshot",
            Some(json!({"stream": 5})),
        );
        let err = request_params::<StateSnapshotMethod>(&req).unwrap_err();
        assert_eq!(err.code, code::INVALID_PARAMS);

        let missing = Notification::new("input.event", None);
        let err = notification_params::<InputEventNotification>(&missing).unwrap_err();
        assert_eq!(err.code, code::INVALID_PARAMS);
    }

    #[test]
    fn typed_notification_and_response_helpers() {
        let ev = ConnectorEvent {
            event: "scene.changed".into(),
            payload: json!({"scene": "A"}),
        };
        let n = notification::<EventEmit>(&ev).unwrap();
        assert_eq!(n.method, "event.emit");
        assert_eq!(notification_params::<EventEmit>(&n).unwrap(), ev);

        let welcome = Welcome {
            negotiated_version: PROTOCOL_VERSION,
            node_id: "n".into(),
            scopes: vec![],
            hub_id: "h".into(),
            hub_version: "0".into(),
        };
        let resp = respond::<SessionHello>(RequestId::Number(1), &welcome).unwrap();
        assert_eq!(response_result::<SessionHello>(&resp).unwrap(), welcome);
    }

    #[test]
    fn response_result_surfaces_remote_errors_and_contract_violations() {
        let remote = Response::failure(Some(RequestId::Number(1)), ErrorObject::unauthorized("no"));
        assert_eq!(
            response_result::<SessionHello>(&remote).unwrap_err().code,
            code::UNAUTHORIZED
        );

        let bad = Response::success(RequestId::Number(1), json!({"unexpected": true}));
        assert_eq!(
            response_result::<SessionHello>(&bad).unwrap_err().code,
            code::INTERNAL_ERROR
        );
    }
}
