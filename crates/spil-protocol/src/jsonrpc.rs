//! JSON-RPC 2.0 envelopes.
//!
//! Params and results stay [`serde_json::Value`] here; [`crate::methods`] layers typed access on top.

use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use ts_rs::TS;

/// Marker that (de)serializes only as the string `"2.0"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, TS)]
#[ts(type = "\"2.0\"")]
pub struct JsonRpcVersion;

const VERSION_STR: &str = "2.0";

impl Serialize for JsonRpcVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(VERSION_STR)
    }
}

impl<'de> Deserialize<'de> for JsonRpcVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        if s == VERSION_STR {
            Ok(Self)
        } else {
            Err(D::Error::custom(format!(
                "unsupported jsonrpc version {s:?}, expected \"2.0\""
            )))
        }
    }
}

impl JsonSchema for JsonRpcVersion {
    fn schema_name() -> Cow<'static, str> {
        "JsonRpcVersion".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "const": "2.0" })
    }
}

/// Request identifier: a number or a string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(untagged)]
pub enum RequestId {
    Number(i64),
    String(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Request {
    pub jsonrpc: JsonRpcVersion,
    pub id: RequestId,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Notification {
    pub jsonrpc: JsonRpcVersion,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub params: Option<Value>,
}

/// Exactly one of `result` or `error` is present on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResponsePayload {
    Result(Value),
    Error(ErrorObject),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Response {
    pub jsonrpc: JsonRpcVersion,
    /// `null` only when the request id could not be determined (parse errors).
    pub id: Option<RequestId>,
    #[serde(flatten)]
    pub payload: ResponsePayload,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ErrorObject {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub data: Option<Value>,
}

/// Standard JSON-RPC error codes and Spil's server-defined range (-32000..=-32099).
pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;

    pub const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32001;
    pub const UNAUTHORIZED: i64 = -32002;
    pub const FORBIDDEN: i64 = -32003;
    pub const NOT_FOUND: i64 = -32004;
    pub const HANDSHAKE_REQUIRED: i64 = -32005;
    pub const STALE_SEQUENCE: i64 = -32006;
}

impl ErrorObject {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    #[must_use]
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    pub fn parse_error(message: impl Into<String>) -> Self {
        Self::new(code::PARSE_ERROR, message)
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(code::INVALID_REQUEST, message)
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(
            code::METHOD_NOT_FOUND,
            format!("method not found: {method}"),
        )
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(code::INVALID_PARAMS, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(code::INTERNAL_ERROR, message)
    }

    pub fn unsupported_protocol_version(message: impl Into<String>) -> Self {
        Self::new(code::UNSUPPORTED_PROTOCOL_VERSION, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(code::UNAUTHORIZED, message)
    }
}

impl fmt::Display for ErrorObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (code {})", self.message, self.code)
    }
}

impl std::error::Error for ErrorObject {}

impl Request {
    pub fn new(id: RequestId, method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JsonRpcVersion,
            id,
            method: method.into(),
            params,
        }
    }
}

impl Notification {
    pub fn new(method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JsonRpcVersion,
            method: method.into(),
            params,
        }
    }
}

impl Response {
    pub fn success(id: RequestId, result: Value) -> Self {
        Self {
            jsonrpc: JsonRpcVersion,
            id: Some(id),
            payload: ResponsePayload::Result(result),
        }
    }

    pub fn failure(id: Option<RequestId>, error: ErrorObject) -> Self {
        Self {
            jsonrpc: JsonRpcVersion,
            id,
            payload: ResponsePayload::Error(error),
        }
    }
}

/// Any incoming JSON-RPC message, classified by shape.
///
/// Deserialization inspects the object's keys first so malformed input yields a specific
/// message instead of an untagged-enum "did not match any variant".
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema, TS)]
#[serde(untagged)]
pub enum Message {
    Request(Request),
    Notification(Notification),
    Response(Response),
}

impl<'de> Deserialize<'de> for Message {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        classify(value).map_err(D::Error::custom)
    }
}

fn classify(value: Value) -> Result<Message, String> {
    let Value::Object(obj) = &value else {
        return Err("JSON-RPC message must be an object".into());
    };
    match obj.get("jsonrpc") {
        None => return Err("missing `jsonrpc` field".into()),
        Some(Value::String(s)) if s == VERSION_STR => {}
        Some(other) => {
            return Err(format!(
                "unsupported `jsonrpc` value {other}, expected \"2.0\""
            ));
        }
    }
    let (has_method, has_id) = (obj.contains_key("method"), obj.contains_key("id"));
    let (has_result, has_error) = (obj.contains_key("result"), obj.contains_key("error"));
    let message = match (has_method, has_result, has_error) {
        (true, false, false) if has_id => serde_json::from_value(value).map(Message::Request),
        (true, false, false) => serde_json::from_value(value).map(Message::Notification),
        (true, _, _) => return Err("message has `method` together with `result` or `error`".into()),
        (false, true, true) => return Err("response has both `result` and `error`".into()),
        (false, false, false) => {
            return Err("message has none of `method`, `result` or `error`".into());
        }
        (false, _, _) if !has_id => return Err("response is missing `id`".into()),
        (false, _, _) => serde_json::from_value(value).map(Message::Response),
    };
    message.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(v: Value) -> Result<Message, String> {
        serde_json::from_value::<Message>(v).map_err(|e| e.to_string())
    }

    #[test]
    fn version_marker_only_accepts_two_point_zero() {
        assert_eq!(serde_json::to_value(JsonRpcVersion).unwrap(), json!("2.0"));
        assert!(serde_json::from_value::<JsonRpcVersion>(json!("1.0")).is_err());
        assert!(serde_json::from_value::<JsonRpcVersion>(json!(2.0)).is_err());
    }

    #[test]
    fn request_wire_shape() {
        let req = Request::new(
            RequestId::Number(7),
            "state.snapshot",
            Some(json!({"stream": "a"})),
        );
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({"jsonrpc": "2.0", "id": 7, "method": "state.snapshot", "params": {"stream": "a"}})
        );
    }

    #[test]
    fn absent_params_are_omitted() {
        let n = Notification::new("ping", None);
        assert_eq!(
            serde_json::to_value(&n).unwrap(),
            json!({"jsonrpc": "2.0", "method": "ping"})
        );
    }

    #[test]
    fn response_wire_shapes_have_exactly_one_of_result_or_error() {
        let ok = Response::success(RequestId::String("x".into()), json!({"a": 1}));
        assert_eq!(
            serde_json::to_value(&ok).unwrap(),
            json!({"jsonrpc": "2.0", "id": "x", "result": {"a": 1}})
        );
        let err = Response::failure(None, ErrorObject::parse_error("bad").with_data(json!(1)));
        assert_eq!(
            serde_json::to_value(&err).unwrap(),
            json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "bad", "data": 1}})
        );
    }

    #[test]
    fn classifier_distinguishes_request_notification_and_response() {
        assert!(matches!(
            parse(json!({"jsonrpc": "2.0", "id": 1, "method": "m"})),
            Ok(Message::Request(r)) if r.id == RequestId::Number(1)
        ));
        assert!(matches!(
            parse(json!({"jsonrpc": "2.0", "method": "m", "params": [1]})),
            Ok(Message::Notification(n)) if n.params == Some(json!([1]))
        ));
        assert!(matches!(
            parse(json!({"jsonrpc": "2.0", "id": "a", "result": null})),
            Ok(Message::Response(Response {
                payload: ResponsePayload::Result(Value::Null),
                ..
            }))
        ));
        assert!(matches!(
            parse(json!({"jsonrpc": "2.0", "id": 2, "error": {"code": -32601, "message": "nope"}})),
            Ok(Message::Response(Response { payload: ResponsePayload::Error(e), .. })) if e.code == code::METHOD_NOT_FOUND
        ));
    }

    #[test]
    fn classifier_gives_clear_errors_for_malformed_input() {
        let cases = [
            (json!([1]), "must be an object"),
            (json!({"id": 1, "method": "m"}), "missing `jsonrpc`"),
            (
                json!({"jsonrpc": "1.0", "method": "m"}),
                "unsupported `jsonrpc`",
            ),
            (
                json!({"jsonrpc": "2.0", "id": 1, "result": 1, "error": {"code": 1, "message": "x"}}),
                "both `result` and `error`",
            ),
            (json!({"jsonrpc": "2.0", "id": 1}), "none of"),
            (json!({"jsonrpc": "2.0", "result": 1}), "missing `id`"),
            (
                json!({"jsonrpc": "2.0", "id": 1, "method": "m", "result": 1}),
                "`method` together with",
            ),
            (
                json!({"jsonrpc": "2.0", "id": 1, "method": 5}),
                "invalid type",
            ),
        ];
        for (input, expected) in cases {
            let err = parse(input.clone()).unwrap_err();
            assert!(
                err.contains(expected),
                "{input}: got {err:?}, wanted {expected:?}"
            );
        }
    }

    #[test]
    fn spil_error_codes_stay_in_the_server_defined_range() {
        for c in [
            code::UNSUPPORTED_PROTOCOL_VERSION,
            code::UNAUTHORIZED,
            code::FORBIDDEN,
            code::NOT_FOUND,
            code::HANDSHAKE_REQUIRED,
            code::STALE_SEQUENCE,
        ] {
            assert!((-32099..=-32000).contains(&c), "{c}");
        }
    }
}
