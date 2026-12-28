use std::collections::BTreeMap;

use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, StatusCode, Upgraded, Url, header, redirect};
use serde::Deserialize;
use serde_json::json;
use spil_protocol::SecretString;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};

use super::{
    Catalog, Error,
    catalog::{Change, MAX_ENTITIES, Snapshot},
};

pub(super) type Socket = WebSocketStream<Upgraded>;
const MAX_MESSAGE: usize = 16 * 1024 * 1024;
const SUBSCRIBE: u64 = 1;
const GET_STATES: u64 = 2;
pub(super) const FIRST_CALL: u64 = GET_STATES + 1;

fn endpoint(raw: &str) -> Result<Url, Error> {
    // URL parsers also normalize missing slashes and backslashes. Reject
    // ambiguous destinations rather than sending the token to a guessed host.
    let address = raw
        .strip_prefix("ws://")
        .or_else(|| raw.strip_prefix("wss://"))
        .ok_or(Error::Endpoint)?;
    if raw.len() > 4096
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
        || address.starts_with('/')
        || address.split('/').next().is_some_and(|s| s.contains('@'))
    {
        return Err(Error::Endpoint);
    }
    let mut url = Url::parse(raw).map_err(|_| Error::Endpoint)?;
    let scheme = match url.scheme() {
        "ws" => "http",
        "wss" => "https",
        _ => return Err(Error::Endpoint),
    };
    if url.query().is_some() || url.fragment().is_some() || !url.has_host() {
        return Err(Error::Endpoint);
    }
    url.set_scheme(scheme).map_err(|_| Error::Endpoint)?;
    Ok(url)
}

#[test]
fn endpoints_are_explicit_and_never_contain_credentials() {
    assert_eq!(
        endpoint("wss://ha.example:8123/prefix/api/websocket")
            .unwrap()
            .as_str(),
        "https://ha.example:8123/prefix/api/websocket",
    );
    for bad in [
        "ws:host/path",
        "ws:///host/path",
        "ws://foo\\bar/path",
        "http://host/",
        "wss://user@ha.example/",
        "wss://ha.example/ws#fragment",
        "ws://ha.example/ws?token=x",
    ] {
        assert!(endpoint(bad).is_err(), "unexpected normalization of {bad}");
    }
}

async fn upgrade(raw: &str) -> Result<Socket, Error> {
    let url = endpoint(raw)?;
    // Use the hub's rustls/platform trust stack for the HTTP/1.1 upgrade.
    // No HA credentials are sent until the peer proves it speaks WebSocket.
    let key = generate_key();
    let response = Client::builder()
        .tls_backend_rustls()
        .http1_only()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .build()
        .map_err(|_| Error::Transport)?
        .get(url)
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, "websocket")
        .header(header::SEC_WEBSOCKET_VERSION, "13")
        .header(header::SEC_WEBSOCKET_KEY, &key)
        .send()
        .await
        .map_err(|_| Error::Transport)?;
    let h = response.headers();
    if response.status() != StatusCode::SWITCHING_PROTOCOLS
        || !h
            .get(header::UPGRADE)
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"))
        || !h
            .get_all(header::CONNECTION)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|v| v.trim().eq_ignore_ascii_case("upgrade"))
        || !h
            .get_all(header::SEC_WEBSOCKET_ACCEPT)
            .iter()
            .map(|v| v.as_bytes())
            .eq([derive_accept_key(key.as_bytes()).as_bytes()])
        || h.contains_key(header::SEC_WEBSOCKET_EXTENSIONS)
        || h.contains_key(header::SEC_WEBSOCKET_PROTOCOL)
    {
        return Err(Error::Protocol);
    }
    let stream = response.upgrade().await.map_err(|_| Error::Transport)?;
    let config = WebSocketConfig::default()
        .max_frame_size(Some(MAX_MESSAGE))
        .max_message_size(Some(MAX_MESSAGE))
        .max_write_buffer_size(256 * 1024);
    Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await)
}

#[derive(Deserialize)]
struct Header<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    id: Option<u64>,
    success: Option<bool>,
}

pub(super) enum Incoming {
    AuthRequired,
    AuthOk,
    Result(u64, bool),
    Snapshot(Snapshot),
    Change(Change),
    Pong,
}

pub(super) async fn receive(ws: &mut Socket) -> Result<Incoming, Error> {
    loop {
        let text = match ws.next().await {
            Some(Ok(Message::Ping(_))) => continue, // tungstenite auto-pongs on read
            Some(Ok(Message::Pong(_))) => return Ok(Incoming::Pong),
            Some(Ok(Message::Text(text))) => text,
            _ => return Err(Error::Transport),
        };
        // Skip HA attributes, service response data and arbitrary peer error text.
        let header: Header<'_> = serde_json::from_str(&text).map_err(|_| Error::Protocol)?;
        return match (header.kind, header.id, header.success) {
            ("auth_required", None, _) => Ok(Incoming::AuthRequired),
            ("auth_ok", None, _) => Ok(Incoming::AuthOk),
            ("result", Some(GET_STATES), Some(true)) => serde_json::from_str(&text)
                .map(Incoming::Snapshot)
                .map_err(|_| Error::Protocol),
            ("result", Some(id), Some(ok)) => Ok(Incoming::Result(id, ok)),
            ("event", Some(SUBSCRIBE), _) => Change::parse(&text).map(Incoming::Change),
            _ => Err(Error::Protocol),
        };
    }
}

pub(super) async fn connect(url: &str, token: &SecretString) -> Result<(Socket, Catalog), Error> {
    if token.expose().is_empty() || token.expose().len() > 8192 {
        return Err(Error::Endpoint);
    }
    let mut ws = upgrade(url).await?;
    if !matches!(receive(&mut ws).await?, Incoming::AuthRequired) {
        return Err(Error::Protocol);
    }
    let auth = json!({"type":"auth", "access_token":token});
    ws.send(Message::text(auth.to_string()))
        .await
        .map_err(|_| Error::Transport)?;
    if !matches!(receive(&mut ws).await?, Incoming::AuthOk) {
        return Err(Error::Protocol);
    }
    let subscribe =
        json!({"type":"subscribe_events", "event_type":"state_changed", "id":SUBSCRIBE});
    ws.send(Message::text(subscribe.to_string()))
        .await
        .map_err(|_| Error::Transport)?;
    // Wait for the subscription barrier before taking the snapshot. Changes
    // received before the barrier are already covered by get_states.
    loop {
        match receive(&mut ws).await? {
            Incoming::Result(SUBSCRIBE, true) => break,
            Incoming::Change(_) => (),
            _ => return Err(Error::Protocol),
        }
    }
    let get = json!({"type":"get_states", "id":GET_STATES});
    ws.send(Message::text(get.to_string()))
        .await
        .map_err(|_| Error::Transport)?;
    let mut changes = BTreeMap::new();
    loop {
        match receive(&mut ws).await? {
            Incoming::Snapshot(snapshot) => return Ok((ws, snapshot.merge(changes)?)),
            Incoming::Change(change) => {
                changes.insert(change.entity_id.clone(), change);
                if changes.len() > MAX_ENTITIES {
                    return Err(Error::Limit);
                }
            }
            _ => return Err(Error::Protocol),
        }
    }
}
