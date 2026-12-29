use std::{collections::BTreeMap, time::Duration};

use futures_util::{SinkExt, StreamExt};
use spil_protocol::{
    Capabilities, Credential, DeltaVerdict, Hello, InputEvent, InputKind, Message, Notification,
    PROTOCOL_VERSION, RequestId, Role, RpcMethod, RpcNotification, Scope, SecretString,
    SequenceTracker, SnapshotRequest, SurfaceDecl, SurfaceId,
    methods::{
        self, InputEventNotification, LayoutChanged, LayoutSelection, RenderDiffNotification,
        SessionHello, StateDeltaNotification, StateSnapshotMethod,
    },
    negotiate,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{mpsc, watch},
    time::{Instant, sleep_until, timeout},
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message as Frame};

use crate::{Action, Failure, Render};

const DEADLINE: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(30);
const MAX_SEQ: u64 = 1 << 53;

pub(super) struct Session {
    pub token: SecretString,
    pub manifest: SurfaceDecl,
    pub output: watch::Sender<Render>,
}

impl Session {
    pub(super) fn offline(&self, error: Failure) {
        self.output.send_replace(Render {
            error: Some(error),
            ..Render::default()
        });
    }

    pub(super) async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        socket: WebSocketStream<S>,
    ) -> Failure {
        let mut wire = Wire(socket);
        match self.run(&mut wire).await {
            Ok(()) => Failure::Transport,
            Err(error) => error,
        }
    }

    async fn run<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        wire: &mut Wire<S>,
    ) -> Result<(), Failure> {
        let hello = Hello {
            role: Role::Surface,
            kind: self.manifest.kind.clone(),
            protocol_version: PROTOCOL_VERSION,
            node_version: env!("CARGO_PKG_VERSION").into(),
            capabilities: Capabilities {
                surfaces: vec![self.manifest.clone()],
                ..Default::default()
            },
            credential: Some(Credential::Bearer {
                token: self.token.clone(),
            }),
        };
        let welcome = timeout(DEADLINE, wire.call::<SessionHello>(1, &hello))
            .await
            .map_err(|_| Failure::Timeout)??;
        if negotiate(PROTOCOL_VERSION, welcome.negotiated_version) != Ok(welcome.negotiated_version)
        {
            return Err(Failure::Protocol);
        }
        if !welcome.scopes.contains(&Scope::SurfacePress) {
            return Err(Failure::Scope);
        }
        let mut id = 2;
        loop {
            let (mut render, mut state) = timeout(DEADLINE, self.snapshot(wire, id))
                .await
                .map_err(|_| Failure::Timeout)??;
            let mut sequence = SequenceTracker::new();
            sequence.on_snapshot(render.seq);
            // Each snapshot gets a distinct queue. Neither pending events nor
            // senders cloned by callbacks can cross a gap or a reconnect.
            let (tx, mut commands) = mpsc::channel(32);
            render.commands = Some(tx);
            self.output.send_replace(render);
            let mut deadline = Instant::now() + IDLE;
            let mut pinged = false;
            loop {
                tokio::select! {
                    incoming = wire.0.next() => {
                        let frame = incoming.and_then(Result::ok).ok_or(Failure::Transport)?;
                        deadline = Instant::now() + IDLE;
                        pinged = false;
                        if let Some(Message::Notification(note)) = parse(frame)?
                            && self.update(note, &mut sequence, &mut state)? {
                            break;
                        }
                    }
                    command = commands.recv() => {
                        let Some(command) = command else { return Ok(()) };
                        wire.write(&self.manifest.id,command.action).await?;
                        if let Some(done) = command.flushed {
                            let _ = done.send(());
                        }
                    }
                    () = sleep_until(deadline) => {
                        if pinged { return Err(Failure::Timeout); }
                        wire.send(Frame::Ping(Default::default())).await?;
                        pinged = true;
                        deadline = Instant::now() + DEADLINE;
                    }
                }
            }
            self.output.send_replace(Render::default());
            id += 1;
        }
    }

    async fn snapshot<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        wire: &mut Wire<S>,
        id: i64,
    ) -> Result<(Render, SequenceTracker), Failure> {
        let request = SnapshotRequest {
            stream: "layout".into(),
        };
        let snapshot = wire.call::<StateSnapshotMethod>(id, &request).await?;
        if snapshot.stream != request.stream || snapshot.seq > MAX_SEQ {
            return Err(Failure::Protocol);
        }
        let mut state = SequenceTracker::new();
        state.on_snapshot(snapshot.seq);
        let mut layout = None;
        loop {
            let Message::Notification(note) = wire.read().await? else {
                continue;
            };
            match note.method.as_str() {
                LayoutChanged::NAME => {
                    layout = methods::notification_params::<LayoutChanged>(&note).ok()
                }
                RenderDiffNotification::NAME => {
                    let diff = methods::notification_params::<RenderDiffNotification>(&note)
                        .map_err(|_| Failure::Protocol)?;
                    if diff.surface != self.manifest.id {
                        continue;
                    }
                    let mut controls: BTreeMap<_, _> = diff
                        .controls
                        .into_iter()
                        .map(|c| (c.control, c.content))
                        .collect();
                    controls.retain(|id, _| self.manifest.controls.iter().any(|key| key.id == *id));
                    if controls.len() != self.manifest.controls.len() || diff.seq > MAX_SEQ {
                        return Err(Failure::Protocol);
                    }
                    return Ok((
                        Render {
                            layout,
                            controls,
                            seq: diff.seq,
                            ..Default::default()
                        },
                        state,
                    ));
                }
                _ => {}
            }
        }
    }

    /// Returns true if the stream needs a new baseline.
    fn update(
        &self,
        note: Notification,
        sequence: &mut SequenceTracker,
        state: &mut SequenceTracker,
    ) -> Result<bool, Failure> {
        match note.method.as_str() {
            LayoutChanged::NAME => {
                if let Ok(info) = methods::notification_params::<LayoutChanged>(&note) {
                    self.output.send_modify(|render| render.layout = Some(info));
                }
            }
            StateDeltaNotification::NAME => {
                let delta = methods::notification_params::<StateDeltaNotification>(&note)
                    .map_err(|_| Failure::Protocol)?;
                if delta.stream.as_str() == "layout" {
                    return Ok(delta.seq > MAX_SEQ || state.on_delta(delta.seq).needs_snapshot());
                }
            }
            RenderDiffNotification::NAME => {
                let diff = methods::notification_params::<RenderDiffNotification>(&note)
                    .map_err(|_| Failure::Protocol)?;
                if diff.surface != self.manifest.id {
                    return Ok(false);
                }
                if diff.seq > MAX_SEQ {
                    return Err(Failure::Protocol);
                }
                match sequence.on_delta(diff.seq) {
                    DeltaVerdict::Stale => {}
                    DeltaVerdict::Apply => self.output.send_modify(|render| {
                        render.seq = diff.seq;
                        for item in diff.controls {
                            if let Some(slot) = render.controls.get_mut(&item.control) {
                                *slot = item.content;
                            }
                        }
                    }),
                    _ => return Ok(true),
                }
            }
            _ => {}
        }
        Ok(false)
    }
}

fn parse(frame: Frame) -> Result<Option<Message>, Failure> {
    match frame {
        Frame::Text(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| Failure::Protocol),
        Frame::Ping(_) | Frame::Pong(_) => Ok(None),
        _ => Err(Failure::Transport),
    }
}

struct Wire<S>(WebSocketStream<S>);

impl<S: AsyncRead + AsyncWrite + Unpin> Wire<S> {
    async fn send(&mut self, frame: Frame) -> Result<(), Failure> {
        timeout(DEADLINE, self.0.send(frame))
            .await
            .map_err(|_| Failure::Timeout)?
            .map_err(|_| Failure::Transport)
    }

    async fn read(&mut self) -> Result<Message, Failure> {
        loop {
            let frame = self
                .0
                .next()
                .await
                .and_then(Result::ok)
                .ok_or(Failure::Transport)?;
            if let Some(message) = parse(frame)? {
                return Ok(message);
            }
        }
    }

    async fn call<M: RpcMethod>(
        &mut self,
        id: i64,
        params: &M::Params,
    ) -> Result<M::Result, Failure> {
        let id = RequestId::Number(id);
        let request = methods::request::<M>(id.clone(), params).map_err(|_| Failure::Protocol)?;
        self.send(Frame::text(
            serde_json::to_string(&request).map_err(|_| Failure::Protocol)?,
        ))
        .await?;
        loop {
            // Old notifications may already be in flight when we request a resync.
            if let Message::Response(response) = self.read().await? {
                if response.id.as_ref() != Some(&id) {
                    return Err(Failure::Protocol);
                }
                return methods::response_result::<M>(&response)
                    .map_err(|e| Failure::Rejected(e.code));
            }
        }
    }

    async fn notify<N: RpcNotification>(&mut self, params: &N::Params) -> Result<(), Failure> {
        let note = methods::notification::<N>(params).map_err(|_| Failure::Protocol)?;
        self.send(Frame::text(
            serde_json::to_string(&note).map_err(|_| Failure::Protocol)?,
        ))
        .await
    }

    async fn write(&mut self, surface: &SurfaceId, action: Action) -> Result<(), Failure> {
        let event = |control, event| InputEvent {
            surface: surface.clone(),
            control,
            event,
        };
        match action {
            Action::Input(control, kind) => {
                self.notify::<InputEventNotification>(&event(control, kind))
                    .await
            }
            Action::Tap(control) => {
                self.notify::<InputEventNotification>(&event(control.clone(), InputKind::Down))
                    .await?;
                self.notify::<InputEventNotification>(&event(control, InputKind::Up))
                    .await
            }
            Action::Select(selection) => self.notify::<LayoutSelection>(&selection).await,
        }
    }
}
