mod session;

use std::{collections::VecDeque, fmt, net::IpAddr, sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use spil_protocol::{
    Capabilities, Credential, Hello, Message, PROTOCOL_VERSION, RequestId, Role, SecretString,
    StatePath,
    jsonrpc::ResponsePayload,
    methods::{self, SessionHello},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    time::{sleep, timeout},
};
use tokio_rustls::{TlsConnector, rustls::pki_types::ServerName};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Message as Frame, protocol::WebSocketConfig},
};
use url::{Host, Url};

use crate::Connector;

const MAX_FRAME: usize = 64 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_millis(500);

trait Transport: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Transport for T {}
type Socket = WebSocketStream<Box<dyn Transport>>;

/// Never attach peer-provided text, URLs, credentials or invocation parameters to errors.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    #[error("expected at least 32 ASCII letters or digits in the connector token")]
    Token,
    #[error("expected pinned wss://HOST/connector or ws://LOOPBACK-IP/connector")]
    Endpoint,
    #[error("invalid connector id")]
    Id,
    #[error("connector hello rejected")]
    Rejected,
    #[error("invalid hub leaf pin or TLS verification failed")]
    Tls,
    #[error("connection lost or timed out")]
    Disconnected,
    #[error("invalid connector protocol message")]
    Protocol,
    #[error("connector message exceeds 64 KiB")]
    TooLarge,
    #[error("connector worker stopped")]
    Stopped,
}

impl From<serde_json::Error> for ClientError {
    fn from(_: serde_json::Error) -> Self {
        Self::Protocol
    }
}

/// An outbound connector session. The hub's leaf pin is mandatory outside local development.
pub struct Client {
    url: Url,
    host: String,
    port: u16,
    tls: Option<(TlsConnector, ServerName<'static>)>,
    token: SecretString,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("pinned", &self.tls.is_some())
            .finish_non_exhaustive()
    }
}

impl Client {
    pub fn new(
        endpoint: &str,
        pin: Option<&str>,
        token: SecretString,
    ) -> Result<Self, ClientError> {
        if token.expose().len() < 32 || !token.expose().bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(ClientError::Token);
        }
        let url = Url::parse(endpoint).map_err(|_| ClientError::Endpoint)?;
        if url.path() != "/connector"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ClientError::Endpoint);
        }
        let port = url
            .port_or_known_default()
            .filter(|p| *p != 0)
            .ok_or(ClientError::Endpoint)?;
        let host = match url.host().ok_or(ClientError::Endpoint)? {
            Host::Ipv4(ip) => ip.to_string(),
            Host::Ipv6(ip) => ip.to_string(),
            Host::Domain(name) => name.to_owned(),
        };
        let tls = match (url.scheme(), pin) {
            ("ws", None) if host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()) => None,
            ("wss", Some(pin)) => {
                let name = ServerName::try_from(host.clone()).map_err(|_| ClientError::Endpoint)?;
                let config = spil_pki::client_config(pin, None).map_err(|_| ClientError::Tls)?;
                Some((TlsConnector::from(Arc::new(config)), name))
            }
            _ => return Err(ClientError::Endpoint),
        };
        Ok(Self {
            url,
            host,
            port,
            tls,
            token,
        })
    }

    /// Reconnect after transport loss with fresh declarations and state. Drop the
    /// future to stop. Authentication, pin and protocol errors are returned.
    pub async fn run(&self, connector: &dyn Connector) -> Result<(), ClientError> {
        let id = connector.id();
        if id.len() > 128 || id.contains('.') || format!("{id}.key").parse::<StatePath>().is_err() {
            return Err(ClientError::Id);
        }
        let mut recent = VecDeque::new();
        let mut delay = RETRY;
        loop {
            let result = match timeout(HANDSHAKE_TIMEOUT, self.connect(connector)).await {
                Ok(Ok((mut socket, capabilities))) => {
                    delay = RETRY;
                    session::serve(&mut socket, connector, &capabilities, &mut recent).await
                }
                Ok(Err(error)) => Err(error),
                Err(_) => Err(ClientError::Disconnected),
            };
            if result != Err(ClientError::Disconnected) {
                return result;
            }
            sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(10));
        }
    }

    async fn connect(
        &self,
        connector: &dyn Connector,
    ) -> Result<(Socket, Capabilities), ClientError> {
        let tcp = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|_| ClientError::Disconnected)?;
        tcp.set_nodelay(true)
            .map_err(|_| ClientError::Disconnected)?;
        let transport: Box<dyn Transport> = match &self.tls {
            Some((tls, name)) => Box::new(tls.connect(name.clone(), tcp).await.map_err(|e| {
                if e.kind() == std::io::ErrorKind::InvalidData {
                    ClientError::Tls
                } else {
                    ClientError::Disconnected
                }
            })?),
            None => Box::new(tcp),
        };
        let config = WebSocketConfig::default()
            .max_frame_size(Some(MAX_FRAME))
            .max_message_size(Some(MAX_FRAME));
        let (mut socket, _) = client_async_with_config(self.url.as_str(), transport, Some(config))
            .await
            .map_err(|_| ClientError::Disconnected)?;
        let hello = Hello {
            role: Role::Connector,
            kind: connector.id().into(),
            protocol_version: PROTOCOL_VERSION,
            node_version: env!("CARGO_PKG_VERSION").into(),
            capabilities: connector.capabilities(),
            credential: Some(Credential::Bearer {
                token: self.token.clone(),
            }),
        };
        let id = RequestId::Number(1);
        send(
            &mut socket,
            &methods::request::<SessionHello>(id.clone(), &hello)?,
        )
        .await?;
        let response = loop {
            if let Some(message) = receive(&mut socket).await? {
                break message;
            }
        };
        let Message::Response(response) = response else {
            return Err(ClientError::Protocol);
        };
        if response.id != Some(id) {
            return Err(ClientError::Protocol);
        }
        if matches!(response.payload, ResponsePayload::Error(_)) {
            return Err(ClientError::Rejected);
        }
        let welcome = methods::response_result::<SessionHello>(&response)
            .map_err(|_| ClientError::Protocol)?;
        if welcome.negotiated_version != PROTOCOL_VERSION || welcome.node_id.as_str() != hello.kind
        {
            return Err(ClientError::Protocol);
        }
        Ok((socket, hello.capabilities))
    }
}

async fn receive(socket: &mut Socket) -> Result<Option<Message>, ClientError> {
    match socket.next().await {
        Some(Ok(Frame::Text(text))) => Ok(Some(serde_json::from_str(&text)?)),
        Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => Ok(None),
        Some(Ok(Frame::Binary(_) | Frame::Frame(_))) => Err(ClientError::Protocol),
        _ => Err(ClientError::Disconnected),
    }
}

async fn send(socket: &mut Socket, message: &impl Serialize) -> Result<(), ClientError> {
    let text = serde_json::to_string(message)?;
    if text.len() > MAX_FRAME {
        return Err(ClientError::TooLarge);
    }
    write(socket, Frame::text(text)).await
}

async fn write(socket: &mut Socket, frame: Frame) -> Result<(), ClientError> {
    timeout(Duration::from_secs(5), socket.send(frame))
        .await
        .map_err(|_| ClientError::Disconnected)?
        .map_err(|_| ClientError::Disconnected)
}
