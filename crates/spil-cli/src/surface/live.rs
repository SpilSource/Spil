use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use spil_protocol::{SecretString, SurfaceDecl};
use tokio::{net::TcpStream, time::timeout};
use tokio_rustls::{
    TlsConnector,
    client::TlsStream,
    rustls::pki_types::{DnsName, ServerName},
};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Message as Frame, protocol::WebSocketConfig},
};

use super::session::{self, Peer};

pub(super) fn authority(value: &str) -> Result<reqwest::Url> {
    name(value)?;
    Ok(reqwest::Url::parse(&format!("wss://{value}/surface"))?)
}

fn name(value: &str) -> Result<ServerName<'static>> {
    if let Ok(addr) = value.parse::<SocketAddr>() {
        ensure!(addr.port() != 0, "expected a nonzero port");
        return Ok(ServerName::from(addr.ip()));
    }
    let (host, port) = value.rsplit_once(':').context("expected HOST:PORT")?;
    ensure!(
        port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>()? != 0,
        "invalid port"
    );
    Ok(ServerName::DnsName(DnsName::try_from(host)?.to_owned()))
}

pub(super) async fn check(
    pad: &SurfaceDecl,
    hub: &str,
    pin: &str,
    token: SecretString,
) -> Result<()> {
    let connector = TlsConnector::from(Arc::new(spil_pki::client_config(pin, None)?));
    for pass in ["connect", "reconnect"] {
        timeout(Duration::from_secs(15), async {
            let tcp = TcpStream::connect(hub).await.context("connecting to hub")?;
            let tls = connector
                .connect(name(hub)?, tcp)
                .await
                .context("TLS failed; verify --fingerprint")?;
            let config = WebSocketConfig::default()
                .max_message_size(Some(1024 * 1024))
                .max_frame_size(Some(1024 * 1024));
            let (mut socket, _) =
                client_async_with_config(format!("wss://{hub}/surface"), tls, Some(config))
                    .await
                    .context("upgrading /surface to WSS")?;
            let mut screen = session::start(&mut socket, pad, token.clone()).await?;
            if pass == "connect" {
                session::probe(&mut socket, pad, &mut screen).await?;
            }
            socket.close(None).await?;
            Ok::<_, anyhow::Error>(())
        })
        .await
        .with_context(|| format!("{pass} timed out"))?
        .with_context(|| format!("{pass} to {hub}"))?;
    }
    Ok(())
}

impl Peer for WebSocketStream<TlsStream<TcpStream>> {
    async fn write(&mut self, text: String) -> Result<()> {
        self.send(Frame::text(text))
            .await
            .context("sending JSON-RPC frame")
    }

    async fn read(&mut self) -> Result<String> {
        loop {
            match self.next().await.context("hub disconnected")?? {
                Frame::Text(text) => return Ok(text.to_string()),
                Frame::Ping(_) | Frame::Pong(_) => continue,
                _ => bail!("connection closed or non-text frame"),
            }
        }
    }
}
