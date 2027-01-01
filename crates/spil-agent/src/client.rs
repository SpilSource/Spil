mod assets;
mod obs;
mod pair;
mod session;

use std::{net::SocketAddr, path::Path, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use serde::{Serialize, de::DeserializeOwned};
use spil_agent_core::Agent;
use spil_platform::TrayStatus;
use spil_protocol::{
    Credential, Hello, Message, PROTOCOL_VERSION, RequestId, Role, Scope, SecretString,
    methods::{self, SessionHello},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::Semaphore,
    task::spawn_blocking,
    time::{sleep, timeout},
};
use tokio_rustls::{TlsConnector, client::TlsStream};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Message as Frame, protocol::WebSocketConfig},
};

use crate::{cli::Hub, credentials::Credentials};
pub(crate) use assets::Assets;

pub(crate) use pair::pair;

trait Transport: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Transport for T {}
type Socket = WebSocketStream<Box<dyn Transport>>;

pub(crate) enum Connection {
    Local(SocketAddr, SecretString),
    Paired(Hub, TlsConnector, Arc<Assets>),
}

impl Connection {
    pub(crate) fn paired(credentials: Credentials, cache_dir: &Path) -> Result<Self> {
        let config = spil_pki::client_config(
            &credentials.fingerprint,
            Some((&credentials.cert, &credentials.key)),
        )?;
        let hub = credentials.hub.parse()?;
        let cache_dir = cache_dir
            .join("sounds")
            .join(spil_pki::fingerprint(&credentials.cert));
        let assets = Assets::new(&hub, config.clone(), &cache_dir)?;
        Ok(Self::Paired(hub, Arc::new(config).into(), Arc::new(assets)))
    }

    fn credential(&self) -> Credential {
        match self {
            Self::Local(_, token) => Credential::Bearer {
                token: token.clone(),
            },
            Self::Paired(..) => Credential::ClientCertificate,
        }
    }

    async fn open(&self) -> Result<Socket> {
        match self {
            Self::Local(addr, _) => {
                let tcp = TcpStream::connect(addr).await?;
                tcp.set_nodelay(true)?;
                upgrade(format!("ws://{addr}/agent"), Box::new(tcp)).await
            }
            Self::Paired(hub, connector, _) => {
                let stream = tls(hub, connector).await?;
                upgrade(format!("wss://{}/agent", hub.address), Box::new(stream)).await
            }
        }
    }
}

const INITIAL_BACKOFF: Duration = Duration::from_millis(500);
const MAX_BACKOFF: Duration = Duration::from_secs(10);
const MAX_FRAME: usize = 64 * 1024;
const MAX_ACTIONS: usize = 4;

// Keep limits across connections: dropping a session cannot stop a blocking OS call.
struct Workers {
    obs: Option<obs::Local>,
    agent: Agent,
    assets: Option<Arc<Assets>>,
    actions: Arc<Semaphore>,
    poll: Arc<Semaphore>,
}

pub(crate) async fn run(
    agent: Agent,
    hub: Connection,
    machine: String,
    obs: Option<SocketAddr>,
) -> Result<Option<crate::update::Verified>> {
    let core = agent.clone();
    let mut capabilities = spawn_blocking(move || {
        core.set_status(TrayStatus::Offline);
        core.capabilities()
    })
    .await?;
    let assets = match &hub {
        Connection::Paired(_, _, assets) => Some(assets.clone()),
        Connection::Local(..) => {
            capabilities.actions.retain(|a| a.id != "audio.play");
            None
        }
    };
    let obs = obs.map(|address| obs::Local::start(address, &mut capabilities));
    let hello = Hello {
        role: Role::Agent,
        kind: machine,
        protocol_version: PROTOCOL_VERSION,
        node_version: env!("CARGO_PKG_VERSION").into(),
        capabilities,
        credential: Some(hub.credential()),
    };
    let workers = Workers {
        obs,
        agent: agent.clone(),
        assets,
        actions: Arc::new(Semaphore::new(MAX_ACTIONS)),
        poll: Arc::new(Semaphore::new(1)),
    };
    let stop = shutdown(agent.clone());
    let updates = crate::update::monitor(workers.assets.as_deref(), &agent);
    tokio::pin!(updates);
    let mut first = true;
    tokio::pin!(stop);
    let mut backoff = INITIAL_BACKOFF;
    loop {
        let connection = tokio::select! {
            result = &mut stop => return result.map(|()|None),
            result = timeout(Duration::from_secs(10), connect(&hub, &hello)) => result,
        };
        if let Ok(Ok(mut socket)) = connection {
            backoff = INITIAL_BACKOFF;
            status(&agent, TrayStatus::Connected).await?;
            if first && workers.assets.is_some() {
                crate::update::welcome();
                first = false;
            }
            let stopped = tokio::select! {
                result = &mut stop => Some(result.map(|()|None)),
                verified=&mut updates=>Some(Ok(Some(verified))),
                _ = session::serve(&mut socket, &hello.kind, &workers) => None,
            };
            let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
            status(&agent, TrayStatus::Offline).await?;
            if let Some(result) = stopped {
                return result;
            }
        }
        // Never log a transport error: a peer may echo credentials or action data.
        eprintln!("Hub offline or session rejected; reconnecting in {backoff:?}");
        tokio::select! {
            result = &mut stop => return result.map(|()|None),
            () = sleep(backoff) => {}
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

async fn status(agent: &Agent, value: TrayStatus) -> Result<()> {
    let agent = agent.clone();
    spawn_blocking(move || agent.set_status(value)).await?;
    Ok(())
}

async fn shutdown(agent: Agent) -> Result<()> {
    #[cfg(unix)]
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    #[cfg(unix)]
    let terminate = term.recv();
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    let tray = async {
        loop {
            let agent = agent.clone();
            if spawn_blocking(move || agent.shutdown_requested()).await? {
                return Ok(());
            }
            sleep(Duration::from_millis(200)).await;
        }
    };
    tokio::select! {
        result = tokio::signal::ctrl_c() => Ok(result?),
        _ = terminate => Ok(()),
        result = tray => result,
    }
}

async fn tls(hub: &Hub, connector: &TlsConnector) -> Result<TlsStream<TcpStream>> {
    let tcp = TcpStream::connect(&hub.address).await?;
    tcp.set_nodelay(true)?;
    Ok(connector.connect(hub.name.clone(), tcp).await?)
}

async fn upgrade(url: String, stream: Box<dyn Transport>) -> Result<Socket> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let (socket, _) = client_async_with_config(url, stream, Some(config)).await?;
    Ok(socket)
}

async fn connect(hub: &Connection, hello: &Hello) -> Result<Socket> {
    let mut socket = hub.open().await?;
    let id = RequestId::Number(1);
    let request = methods::request::<SessionHello>(id.clone(), hello)?;
    send(&mut socket, &request).await?;
    let Message::Response(response) = receive(&mut socket).await? else {
        bail!("missing welcome");
    };
    ensure!(response.id == Some(id), "unexpected response");
    let welcome = methods::response_result::<SessionHello>(&response)?;
    ensure!(
        welcome.negotiated_version == PROTOCOL_VERSION
            && welcome.node_id.as_str() == hello.kind
            && welcome.scopes.contains(&Scope::Agent),
        "invalid welcome"
    );
    Ok(socket)
}

async fn receive<T: DeserializeOwned>(socket: &mut Socket) -> Result<T> {
    loop {
        match socket.next().await.context("connection closed")?? {
            Frame::Text(text) => return Ok(serde_json::from_str(&text)?),
            Frame::Ping(_) | Frame::Pong(_) => continue,
            _ => bail!("connection closed or invalid frame"),
        }
    }
}

async fn send(socket: &mut Socket, message: &impl Serialize) -> Result<()> {
    let frame = Frame::text(serde_json::to_string(message)?);
    timeout(Duration::from_secs(5), socket.send(frame)).await??;
    Ok(())
}

#[cfg(test)]
mod tests;
