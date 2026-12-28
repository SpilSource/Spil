use std::net::SocketAddr;

use base64::prelude::{BASE64_STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use spil_protocol::SecretString;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

use super::{Error, state::State};

type Socket = WebSocketStream<TcpStream>;

// General, Config, Scenes, Inputs, Outputs. No high-volume subscriptions.
const EVENTS: u32 = 1 | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 6);
const MAX_BYTES: usize = 1024 * 1024;

pub(super) struct Session {
    socket: Socket,
    sequence: u64,
    pub(super) state: State,
}

impl Session {
    pub(super) async fn connect(
        address: SocketAddr,
        password: Option<&SecretString>,
    ) -> Result<Self, Error> {
        // Upgrade the already-connected socket: never resolve a hostname or follow a redirect.
        let tcp = TcpStream::connect(address)
            .await
            .map_err(|_| Error::Connection)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_BYTES))
            .max_frame_size(Some(MAX_BYTES));
        let (mut socket, _) =
            client_async_with_config(format!("ws://{address}/"), tcp, Some(config))
                .await
                .map_err(|_| Error::Connection)?;
        identify(&mut socket, password).await?;
        let mut session = Self {
            socket,
            sequence: 0,
            state: State::default(),
        };
        session.snapshot().await?;
        Ok(session)
    }

    pub(super) async fn event(&mut self) -> Result<(), Error> {
        let (5, data) = read(&mut self.socket).await? else {
            return Err(Error::Protocol);
        };
        self.state.event(data)
    }

    pub(super) async fn request(
        &mut self,
        method: &'static str,
        params: Value,
    ) -> Result<Value, Error> {
        self.sequence += 1;
        let id = self.sequence.to_string();
        let payload = json!({"requestType":method, "requestId":id, "requestData":params});
        send(&mut self.socket, 6, payload).await?;
        // OBS events may precede the response, even for an action we just sent.
        loop {
            let (op, mut data) = read(&mut self.socket).await?;
            match op {
                5 => self.state.event(data)?,
                7 if data["requestType"] == method && data["requestId"] == id => {
                    let status = &data["requestStatus"];
                    let code = status["code"].as_u64().ok_or(Error::Protocol)?;
                    return match (status["result"].as_bool(), code) {
                        (Some(true), 100) => Ok(data["responseData"].take()),
                        (Some(false), _) => Err(Error::Rejected(method, code)),
                        _ => Err(Error::Protocol),
                    };
                }
                _ => return Err(Error::Protocol),
            }
        }
    }
}

async fn identify(socket: &mut Socket, password: Option<&SecretString>) -> Result<(), Error> {
    let (0, hello) = read(socket).await? else {
        return Err(Error::Protocol);
    };
    if hello["rpcVersion"].as_u64().unwrap_or_default() < 1 {
        return Err(Error::Protocol);
    }
    let mut identify = json!({"rpcVersion":1, "eventSubscriptions":EVENTS});
    if let Some(auth) = hello.get("authentication") {
        let password = password.ok_or(Error::Password)?;
        let salt = auth["salt"].as_str().ok_or(Error::Protocol)?;
        let challenge = auth["challenge"].as_str().ok_or(Error::Protocol)?;
        let secret = digest(password.expose(), salt);
        identify["authentication"] = digest(&secret, challenge).into();
    }
    send(socket, 1, identify).await?;
    let (2, identified) = read(socket).await? else {
        return Err(Error::Protocol);
    };
    if identified["negotiatedRpcVersion"] != 1 {
        return Err(Error::Protocol);
    }
    Ok(())
}

fn digest(left: &str, right: &str) -> String {
    BASE64_STANDARD.encode(
        Sha256::new()
            .chain_update(left)
            .chain_update(right)
            .finalize(),
    )
}

async fn send(socket: &mut Socket, op: u8, data: Value) -> Result<(), Error> {
    let frame = json!({"op":op, "d":data}).to_string();
    socket
        .send(Message::Text(frame.into()))
        .await
        .map_err(|_| Error::Connection)
}

async fn read(socket: &mut Socket) -> Result<(u64, Value), Error> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => {
                let mut frame: Value = serde_json::from_str(&text).map_err(|_| Error::Protocol)?;
                let op = frame["op"].as_u64().ok_or(Error::Protocol)?;
                if !frame["d"].is_object() {
                    return Err(Error::Protocol);
                }
                return Ok((op, frame["d"].take()));
            }
            // Tungstenite queues the pong for the next read/write.
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            _ => return Err(Error::Connection),
        }
    }
}
