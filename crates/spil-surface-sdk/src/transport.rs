use std::{sync::Arc, time::Duration};

use tokio::{
    net::TcpStream,
    time::{sleep, timeout},
};
use tokio_rustls::{TlsConnector, client::TlsStream, rustls::pki_types::ServerName};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config, tungstenite::protocol::WebSocketConfig,
};
use url::Url;

use crate::{ConfigError, Failure, session::Session};

const INITIAL: Duration = Duration::from_millis(500);
const MAX_MESSAGE: usize = 1024 * 1024;

pub(super) struct Endpoint {
    url: Url,
    host: String,
    port: u16,
    name: ServerName<'static>,
    tls: TlsConnector,
}

impl Endpoint {
    pub(super) fn new(address: &str, pin: &str) -> Result<Self, ConfigError> {
        let mut url = if address.contains("://") {
            Url::parse(address)
        } else {
            Url::parse(&format!("wss://{address}"))
        }
        .map_err(|_| ConfigError::Address)?;
        if !matches!(url.scheme(), "https" | "wss")
            || !matches!(url.path(), "/" | "/surface")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ConfigError::Address);
        }
        url.set_scheme("wss").map_err(|_| ConfigError::Address)?;
        url.set_path("/surface");
        let host = url
            .host_str()
            .ok_or(ConfigError::Address)?
            .trim_matches(['[', ']'])
            .to_owned();
        let name = ServerName::try_from(host.clone()).map_err(|_| ConfigError::Address)?;
        let port = url
            .port_or_known_default()
            .filter(|p| *p != 0)
            .ok_or(ConfigError::Address)?;
        let tls = TlsConnector::from(Arc::new(
            spil_pki::client_config(pin, None).map_err(|_| ConfigError::Pin)?,
        ));
        Ok(Self {
            url,
            host,
            port,
            name,
            tls,
        })
    }

    async fn open(&self) -> Result<WebSocketStream<TlsStream<TcpStream>>, Failure> {
        let tcp = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|_| Failure::Transport)?;
        tcp.set_nodelay(true).map_err(|_| Failure::Transport)?;
        let stream = self
            .tls
            .connect(self.name.clone(), tcp)
            .await
            .map_err(|_| Failure::Transport)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let (socket, _) = client_async_with_config(self.url.as_str(), stream, Some(config))
            .await
            .map_err(|_| Failure::Transport)?;
        Ok(socket)
    }

    pub(super) async fn run(self, session: Session) {
        let mut backoff = INITIAL;
        loop {
            let failure = match timeout(Duration::from_secs(10), self.open()).await {
                Ok(Ok(socket)) => session.serve(socket).await,
                Ok(Err(error)) => error,
                Err(_) => Failure::Timeout,
            };
            if session.output.borrow().commands.is_some() {
                backoff = INITIAL;
            }
            session.offline(failure);
            sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(10));
        }
    }
}
