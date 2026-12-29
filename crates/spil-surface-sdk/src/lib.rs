//! A surface sends raw input and displays the hub's latest render.
//! Start a [`SurfaceClient`] inside Tokio and subscribe with [`SurfaceClient::watch`].

mod session;
mod transport;

use std::{collections::BTreeMap, sync::Arc};

pub use spil_protocol as protocol;
pub use spil_protocol::{
    ControlContent, ControlId, InputKind, SecretString, SurfaceDecl,
    methods::{LayoutInfo, LayoutSelect},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
};
use tokio_tungstenite::WebSocketStream;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("expected HOST:PORT, an HTTPS origin or a wss:// endpoint at /surface")]
    Address,
    #[error("expected a lowercase SHA-256 hub certificate fingerprint")]
    Pin,
    #[error("expected a nonempty surface bearer token")]
    Token,
    #[error("expected a surface kind, bounded IDs and 1–512 controls")]
    Manifest,
    #[error(transparent)]
    Grid(#[from] protocol::SurfaceError),
}

/// Session failures are safe to display. No peer-supplied error text is retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    #[error("hub connection failed or closed")]
    Transport,
    #[error("hub timed out")]
    Timeout,
    #[error("invalid hub message or unsupported version")]
    Protocol,
    #[error("hub rejected the request (JSON-RPC code {0})")]
    Rejected(i64),
    #[error("missing surface:press scope")]
    Scope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InputError {
    #[error("surface is offline or resynchronizing")]
    Offline,
    #[error("control is not in this surface's manifest")]
    UnknownControl,
    #[error("value must be in 0..=1")]
    InvalidValue,
    #[error("surface input queue is full")]
    Busy,
}

/// Latest complete control map. `Clear` is an explicit hub instruction.
#[derive(Debug, Default, Clone)]
pub struct Render {
    pub layout: Option<LayoutInfo>,
    pub controls: BTreeMap<ControlId, ControlContent>,
    pub seq: u64,
    pub error: Option<Failure>,
    commands: Option<mpsc::Sender<Command>>,
}

impl Render {
    /// True only after a snapshot and full render for the current connection.
    pub fn online(&self) -> bool {
        self.commands.as_ref().is_some_and(|tx| !tx.is_closed())
    }

    fn enqueue(
        &self,
        action: Action,
        flushed: Option<oneshot::Sender<()>>,
    ) -> Result<(), InputError> {
        let tx = self.commands.as_ref().ok_or(InputError::Offline)?;
        if let Action::Input(control, _) | Action::Tap(control) = &action
            && !self.controls.contains_key(control)
        {
            return Err(InputError::UnknownControl);
        }
        if let Action::Input(_, InputKind::Value { v }) = &action
            && !(0.0..=1.0).contains(v)
        {
            return Err(InputError::InvalidValue);
        }
        tx.try_send(Command { action, flushed })
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => InputError::Busy,
                mpsc::error::TrySendError::Closed(_) => InputError::Offline,
            })
    }
}

#[derive(Debug)]
enum Action {
    Input(ControlId, InputKind),
    Tap(ControlId),
    Select(LayoutSelect),
}

#[derive(Debug)]
struct Command {
    action: Action,
    flushed: Option<oneshot::Sender<()>>,
}

#[derive(Debug)]
struct Driver(JoinHandle<()>);

impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Cloneable handle. Dropping the last handle stops the connection task.
#[derive(Debug, Clone)]
pub struct SurfaceClient {
    render: watch::Receiver<Render>,
    _driver: Arc<Driver>,
}

impl SurfaceClient {
    /// Start pinned WSS with automatic backoff. Connection status arrives via [`Self::watch`].
    pub fn connect(
        hub: &str,
        fingerprint: &str,
        token: SecretString,
        manifest: SurfaceDecl,
    ) -> Result<Self, ConfigError> {
        let endpoint = transport::Endpoint::new(hub, fingerprint)?;
        Self::start(token, manifest, move |session| endpoint.run(session))
    }

    /// Run one session over an upgraded socket. The caller must authenticate and
    /// encrypt the transport before handing it the bearer token.
    pub fn from_socket<S>(
        socket: WebSocketStream<S>,
        token: SecretString,
        manifest: SurfaceDecl,
    ) -> Result<Self, ConfigError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        Self::start(token, manifest, move |session| async move {
            let error = session.serve(socket).await;
            session.offline(error);
        })
    }

    fn start<F>(
        token: SecretString,
        manifest: SurfaceDecl,
        run: impl FnOnce(session::Session) -> F,
    ) -> Result<Self, ConfigError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        if token.expose().trim().is_empty() {
            return Err(ConfigError::Token);
        }
        let valid = |id: &str| !id.trim().is_empty() && id.len() <= 128;
        if !valid(&manifest.kind)
            || !valid(manifest.id.as_str())
            || !(1..=512).contains(&manifest.controls.len())
            || manifest.controls.iter().any(|c| !valid(c.id.as_str()))
        {
            return Err(ConfigError::Manifest);
        }
        manifest.validate()?;
        let (output, render) = watch::channel(Render::default());
        let driver = tokio::spawn(run(session::Session {
            token,
            manifest,
            output,
        }));
        Ok(Self {
            render,
            _driver: Arc::new(Driver(driver)),
        })
    }

    /// Borrow the current state before waiting for changes. Do not hold a watch
    /// borrow across `.await`; clone any content needed by an async renderer.
    pub fn watch(&self) -> watch::Receiver<Render> {
        self.render.clone()
    }

    /// Non-blocking, bounded input for native event callbacks.
    pub fn try_input(
        &self,
        control: impl Into<ControlId>,
        event: InputKind,
    ) -> Result<(), InputError> {
        self.render
            .borrow()
            .enqueue(Action::Input(control.into(), event), None)
    }

    /// Queue a down/up pair as one command on the current session.
    pub fn try_tap(&self, control: impl Into<ControlId>) -> Result<(), InputError> {
        self.render
            .borrow()
            .enqueue(Action::Tap(control.into()), None)
    }

    /// Send raw input and wait for the local socket write, not action completion.
    pub async fn input(
        &self,
        control: impl Into<ControlId>,
        event: InputKind,
    ) -> Result<(), InputError> {
        self.send(Action::Input(control.into(), event)).await
    }

    /// Flush a down/up pair on one session, useful for a launcher or shortcut.
    pub async fn tap(&self, control: impl Into<ControlId>) -> Result<(), InputError> {
        self.send(Action::Tap(control.into())).await
    }

    /// Ask the hub to change navigation, pin or context preferences.
    pub async fn select(&self, selection: LayoutSelect) -> Result<(), InputError> {
        self.send(Action::Select(selection)).await
    }

    async fn send(&self, action: Action) -> Result<(), InputError> {
        let (tx, rx) = oneshot::channel();
        self.render.borrow().enqueue(action, Some(tx))?;
        rx.await.map_err(|_| InputError::Offline)
    }
}
