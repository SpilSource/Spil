use anyhow::{Context, Result, anyhow, bail, ensure};
use spil_protocol::{
    Capabilities, Credential, Hello, InputEvent, InputKind, Message, PROTOCOL_VERSION, RequestId,
    Role, RpcMethod, RpcNotification, Scope, SecretString, SnapshotRequest, SurfaceDecl,
    methods::{
        self, InputEventNotification, LayoutChanged, RenderDiffNotification, SessionHello,
        StateSnapshotMethod,
    },
    negotiate,
};

use super::{render::Screen, unknown};

pub(super) trait Peer {
    async fn write(&mut self, text: String) -> Result<()>;
    async fn read(&mut self) -> Result<String>;

    async fn receive(&mut self) -> Result<Message> {
        serde_json::from_str(&self.read().await?).map_err(|_| anyhow!("invalid JSON-RPC 2.0 frame"))
    }

    async fn notice<N: RpcNotification>(&mut self) -> Result<N::Params> {
        let Message::Notification(note) = self.receive().await? else {
            bail!("expected a {} notification", N::NAME);
        };
        ensure!(note.method == N::NAME, "expected {} notification", N::NAME);
        methods::notification_params::<N>(&note)
            .map_err(|_| anyhow!("malformed {} params", N::NAME))
    }
}

pub(super) async fn start(
    peer: &mut impl Peer,
    pad: &SurfaceDecl,
    token: SecretString,
) -> Result<Screen> {
    let hello = Hello {
        role: Role::Surface,
        kind: pad.kind.clone(),
        protocol_version: PROTOCOL_VERSION,
        node_version: env!("CARGO_PKG_VERSION").into(),
        capabilities: Capabilities {
            surfaces: vec![pad.clone()],
            ..Default::default()
        },
        credential: Some(Credential::Bearer { token }),
    };
    let request = methods::request::<SessionHello>(RequestId::Number(1), &hello)?;
    let text = serde_json::to_string(&request)?;
    ensure!(text.len() <= 64 * 1024, "session.hello exceeds 64 KiB");
    peer.write(text).await?;
    let welcome = result::<SessionHello>(peer.receive().await.context("waiting for welcome")?, 1)?;
    let version = welcome.negotiated_version;
    ensure!(
        negotiate(PROTOCOL_VERSION, version)? == version,
        "unsupported negotiated version {version}"
    );
    ensure!(
        !welcome.node_id.as_str().is_empty() && !welcome.hub_id.is_empty(),
        "missing welcome identity"
    );
    ensure!(
        welcome.scopes.contains(&Scope::SurfacePress),
        "welcome missing surface:press scope"
    );
    let mut screen = Screen::default();
    snapshot(peer, pad, &mut screen, 2)
        .await
        .context("initial layout snapshot")?;
    Ok(screen)
}

pub(super) async fn probe(
    peer: &mut impl Peer,
    pad: &SurfaceDecl,
    screen: &mut Screen,
) -> Result<()> {
    // Even an implementation that misroutes this ID cannot match a preceding down.
    let note = methods::notification::<InputEventNotification>(&InputEvent {
        surface: pad.id.clone(),
        control: unknown(pad),
        event: InputKind::Up,
    })?;
    peer.write(serde_json::to_string(&note)?).await?;
    snapshot(peer, pad, screen, 3)
        .await
        .context("resync after unknown control input")
}

async fn snapshot(
    peer: &mut impl Peer,
    pad: &SurfaceDecl,
    screen: &mut Screen,
    id: i64,
) -> Result<()> {
    let request = methods::request::<StateSnapshotMethod>(
        RequestId::Number(id),
        &SnapshotRequest {
            stream: "layout".into(),
        },
    )?;
    peer.write(serde_json::to_string(&request)?).await?;
    // Live updates already in flight can precede the reply on a subscribed socket.
    let reply = loop {
        match peer.receive().await? {
            Message::Notification(note)
                if id == 3 && note.method == RenderDiffNotification::NAME =>
            {
                let diff = methods::notification_params::<RenderDiffNotification>(&note)
                    .map_err(|_| anyhow!("invalid render.diff"))?;
                screen.delta(pad, diff)?;
            }
            Message::Notification(note) if id == 3 && note.method == LayoutChanged::NAME => {
                methods::notification_params::<LayoutChanged>(&note)
                    .map_err(|_| anyhow!("invalid layout.changed"))?;
            }
            message => break result::<StateSnapshotMethod>(message, id)?,
        }
    };
    ensure!(
        reply.stream.as_str() == "layout" && reply.entries.is_empty(),
        "expected an empty layout state.snapshot"
    );
    peer.notice::<LayoutChanged>()
        .await
        .context("waiting for layout.changed")?;
    let diff = peer
        .notice::<RenderDiffNotification>()
        .await
        .context("waiting for render.diff")?;
    screen.snapshot(pad, diff)
}

fn result<M: RpcMethod>(message: Message, id: i64) -> Result<M::Result> {
    let Message::Response(response) = message else {
        bail!("expected {} response", M::NAME);
    };
    ensure!(
        response.id == Some(RequestId::Number(id)),
        "wrong {} response id",
        M::NAME
    );
    // A broken peer could reflect the bearer in its error message or data.
    methods::response_result::<M>(&response)
        .map_err(|err| anyhow!("{} failed (JSON-RPC code {})", M::NAME, err.code))
}
