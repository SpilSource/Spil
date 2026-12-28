//! One direct request to a hub-configured endpoint. Never retain transport errors:
//! even their Debug output can include the endpoint and its query.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Method, Url};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema, schema_for};
use serde::Deserialize;
use serde_json::Value;
use spil_model::secret::SecretRef;
use spil_protocol::{ActionDecl, SecretString, SideEffect};

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];
const MAX_URL: usize = 2048;
const MAX_HEADERS: usize = 32;
const HEADER_BYTES: usize = 16 * 1024;
const BODY_BYTES: usize = 64 * 1024;
const BODY_DEPTH: usize = 32;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("invalid webhook parameters or secret reference")]
    Params,
    #[error("invalid webhook URL")]
    Url,
    #[error("webhook secrets require HTTPS or loopback")]
    Insecure,
    #[error("invalid or reserved webhook header")]
    Header,
    #[error("webhook secret unavailable")]
    Missing,
    #[error("webhook request exceeds size or nesting limit")]
    Limit,
    #[error("webhook request timed out")]
    Timeout,
    #[error("webhook transport failed")]
    Transport,
    #[error("webhook returned HTTP {0}")]
    Status(u16),
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default = "post")]
    #[schemars(schema_with = "method_schema")]
    method: String,
    #[serde(default)]
    headers: BTreeMap<String, Header>,
    #[serde(default)]
    body: Value,
}

fn post() -> String {
    "POST".into()
}

fn method_schema(_: &mut SchemaGenerator) -> Schema {
    json_schema!({"type": "string", "enum": METHODS})
}

#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum Header {
    Literal(String),
    Reference(SecretRef),
}

pub fn action() -> ActionDecl {
    ActionDecl {
        id: "send".into(),
        title: "Send webhook".into(),
        description: None,
        params_schema: schema_for!(Params).to_value(),
        side_effect: SideEffect::Network,
    }
}

fn charge(budget: &mut usize, bytes: usize) -> Result<(), Error> {
    *budget = budget.checked_sub(bytes).ok_or(Error::Limit)?;
    Ok(())
}

// Bound recursion and allocations before serde clones arbitrary JSON into Params.
fn bound(value: &Value, depth: usize, budget: &mut usize) -> Result<(), Error> {
    if depth > BODY_DEPTH + 1 {
        return Err(Error::Limit);
    }
    charge(budget, 1)?;
    match value {
        Value::Array(values) => {
            for value in values {
                bound(value, depth + 1, budget)?;
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                charge(budget, key.len())?;
                bound(value, depth + 1, budget)?;
            }
        }
        Value::String(s) => charge(budget, s.len())?,
        _ => {}
    }
    Ok(())
}

fn parse(params: &Value) -> Result<Params, Error> {
    if !params.is_object() {
        return Err(Error::Params);
    }
    if let Some(headers) = params["headers"].as_object() {
        if headers.len() > MAX_HEADERS {
            return Err(Error::Limit);
        }
        // Serde also accepts positional arrays for structs such as SecretRef.
        if headers.values().any(Value::is_array) {
            return Err(Error::Header);
        }
    }
    let mut budget = 2 * BODY_BYTES;
    bound(params, 0, &mut budget)?;
    let parsed = Params::deserialize(params).map_err(|_| Error::Params)?;
    if !METHODS.contains(&parsed.method.as_str()) {
        return Err(Error::Params);
    }
    encode(&parsed.body)?;
    Ok(parsed)
}

fn header_name(name: &str, field: &Header) -> Result<HeaderName, Error> {
    let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| Error::Header)?;
    // Some upstream gateways map underscores and hyphens to the same field.
    match name.as_str().replace('_', "-").as_str() {
        "authorization" | "cookie" | "x-api-key" if matches!(field, Header::Literal(_)) => {
            Err(Error::Header)
        }
        "host"
        | "connection"
        | "content-length"
        | "transfer-encoding"
        | "te"
        | "trailer"
        | "expect"
        | "upgrade"
        | "keep-alive"
        | "proxy-connection"
        | "proxy-authorization"
        | "proxy-authenticate"
        | "http2-settings" => Err(Error::Header),
        _ => Ok(name),
    }
}

fn headers<'a>(
    fields: BTreeMap<String, Header>,
    lookup: &mut impl FnMut(&str) -> Result<&'a str, Error>,
) -> Result<HeaderMap, Error> {
    let mut headers = HeaderMap::new();
    let mut budget = HEADER_BYTES;
    for (name, field) in fields {
        charge(&mut budget, name.len() + 4)?;
        let name = header_name(&name, &field)?;
        let value = match &field {
            Header::Literal(value) => value.as_str(),
            Header::Reference(reference) => lookup(reference.secret.as_str())?,
        };
        charge(&mut budget, value.len())?;
        let mut value = HeaderValue::from_bytes(value.as_bytes()).map_err(|_| Error::Header)?;
        value.set_sensitive(true);
        if headers.insert(name, value).is_some() {
            return Err(Error::Header);
        }
    }
    Ok(headers)
}

fn substitute<'a>(
    value: &mut Value,
    lookup: &mut impl FnMut(&str) -> Result<&'a str, Error>,
    budget: &mut usize,
) -> Result<(), Error> {
    match value {
        Value::Object(map) if map.contains_key("secret") => {
            let reference = SecretRef::deserialize(&*value).map_err(|_| Error::Params)?;
            let text = lookup(reference.secret.as_str())?;
            // Repeating a reference must not multiply a large secret without bound.
            charge(budget, text.len())?;
            *value = Value::String(text.to_owned());
        }
        Value::Array(values) => {
            for child in values {
                substitute(child, lookup, budget)?;
            }
        }
        Value::Object(map) => {
            for child in map.values_mut() {
                substitute(child, lookup, budget)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn encode(body: &Value) -> Result<Vec<u8>, Error> {
    let bytes = serde_json::to_vec(body).map_err(|_| Error::Params)?;
    if bytes.len() > BODY_BYTES {
        return Err(Error::Limit);
    }
    Ok(bytes)
}

/// Validate the action before asking the vault for just the referenced names.
pub fn references(params: &Value) -> Result<BTreeSet<String>, Error> {
    let mut request = parse(params)?;
    let mut names = BTreeSet::new();
    let mut collect = |name: &str| {
        names.insert(name.to_owned());
        Ok("")
    };
    headers(request.headers, &mut collect)?;
    let mut budget = BODY_BYTES;
    substitute(&mut request.body, &mut collect, &mut budget)?;
    Ok(names)
}

fn endpoint(raw: &str) -> Result<Url, Error> {
    if raw.len() > MAX_URL
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(Error::Url);
    }
    let (_, rest) = raw.split_once(':').ok_or(Error::Url)?;
    let rest = rest.strip_prefix("//").ok_or(Error::Url)?;
    let authority = rest.split(['/', '?', '#']).next().ok_or(Error::Url)?;
    if authority.is_empty() || authority.contains('@') {
        return Err(Error::Url);
    }
    let url = Url::parse(raw).map_err(|_| Error::Url)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.as_str().len() > MAX_URL
    {
        return Err(Error::Url);
    }
    Ok(url)
}

fn allows_secrets(url: &Url) -> bool {
    url.scheme() == "https"
        || url.host_str().is_some_and(|host| {
            matches!(host, "localhost" | "[::1]")
                || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
        })
}

fn transport(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport
    }
}

/// Send once. `url` comes from trusted operator settings, never action parameters.
pub async fn send(
    url: &str,
    params: &Value,
    secrets: &BTreeMap<String, SecretString>,
) -> Result<(), Error> {
    let url = endpoint(url)?;
    let mut request = parse(params)?;
    let secure = allows_secrets(&url);
    let mut lookup = |name: &str| {
        if !secure {
            return Err(Error::Insecure);
        }
        secrets
            .get(name)
            .map(SecretString::expose)
            .ok_or(Error::Missing)
    };
    let method = Method::from_bytes(request.method.as_bytes()).map_err(|_| Error::Params)?;
    let mut headers = headers(request.headers, &mut lookup)?;
    let body = if params.get("body").is_some() {
        let mut budget = BODY_BYTES;
        substitute(&mut request.body, &mut lookup, &mut budget)?;
        headers
            .entry(CONTENT_TYPE)
            .or_insert(HeaderValue::from_static("application/json"));
        Some(encode(&request.body)?)
    } else {
        None
    };
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(10))
        .http1_only()
        .http1_max_headers(64)
        // Never trust the system resolver with the cleartext loopback exception.
        .resolve_to_addrs(
            "localhost",
            &[
                (Ipv4Addr::LOCALHOST, 0).into(),
                (Ipv6Addr::LOCALHOST, 0).into(),
            ],
        )
        .build()
        .map_err(transport)?;
    let mut builder = client.request(method, url).headers(headers);
    if let Some(body) = body {
        builder = builder.body(body);
    }
    // Drop the response without reading or retaining its body or reason phrase.
    let status = builder.send().await.map_err(transport)?.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(Error::Status(status.as_u16()))
    }
}

#[cfg(test)]
#[path = "webhook_tests.rs"]
mod tests;
