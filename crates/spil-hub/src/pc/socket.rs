use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message as Frame, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response as HttpResponse};
use axum::{Extension, extract::State};
use spil_protocol::methods::{
    self, ActionInvokeMethod, ActionLifecycleNotification, SessionHello, StateDeltaNotification,
    StateSnapshotMethod,
};
use spil_protocol::{
    ActionInvoke, ActionPhase, Credential, DeltaVerdict, ErrorObject, Hello, Message,
    PROTOCOL_VERSION, RequestId, Response, Role, RpcMethod, RpcNotification, Scope,
    SequenceTracker, SnapshotRequest, StateValue, Welcome, negotiate,
};
use subtle::ConstantTimeEq;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until, timeout};

use super::{Entries, Pc, Peer};
use crate::AppState;
use crate::security::{Lease, TlsPeer};
use crate::state::MAX_SEQUENCE;

const SYNC: Duration = Duration::from_secs(10);
const ACTION: Duration = Duration::from_secs(30);

pub(crate) async fn upgrade(
    State(hub): State<AppState>,
    headers: HeaderMap,
    peer: Option<Extension<TlsPeer>>,
    upgrade: WebSocketUpgrade,
) -> HttpResponse {
    let Some(pc) = hub.pc.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let lease = match (&hub.security, peer) {
        (Some(s), Some(Extension(peer))) => match s.certificate(&peer).await {
            Ok(lease) => Some(lease),
            Err(error) => return error.into_response(),
        },
        (None, None) if crate::session::local_host(&headers) => None,
        _ => return StatusCode::FORBIDDEN.into_response(),
    };
    upgrade
        .max_message_size(65536)
        .max_frame_size(65536)
        .on_upgrade(move |socket| serve(socket, hub, pc, lease))
}

async fn send(socket: &mut WebSocket, message: Message) -> Option<()> {
    let text = serde_json::to_string(&message).ok()?;
    timeout(
        Duration::from_secs(5),
        socket.send(Frame::Text(text.into())),
    )
    .await
    .ok()?
    .ok()
}

fn authenticate(hello: &Hello, pc: &Pc, hub: &AppState, lease: Option<&Lease>) -> Option<Welcome> {
    let valid = match (lease, &hello.credential) {
        (Some(lease), Some(Credential::ClientCertificate)) => lease.device.name == hello.kind,
        (None, Some(Credential::Bearer { token })) if hub.security.is_none() => bool::from(
            token
                .expose()
                .as_bytes()
                .ct_eq(pc.token.as_ref()?.expose().as_bytes()),
        ),
        _ => false,
    };
    if hello.role != Role::Agent
        || !valid
        || !pc.group.members.contains(&hello.kind)
        || !hello.capabilities.surfaces.is_empty()
    {
        return None;
    }
    Some(Welcome {
        negotiated_version: negotiate(PROTOCOL_VERSION, hello.protocol_version).ok()?,
        node_id: hello.kind.clone().into(),
        scopes: vec![Scope::Agent],
        hub_id: hub.hub_id.to_string(),
        hub_version: env!("CARGO_PKG_VERSION").into(),
    })
}

async fn serve(mut socket: WebSocket, hub: AppState, pc: Arc<Pc>, mut lease: Option<Lease>) {
    let started = Instant::now();
    let Ok(Some(Ok(Frame::Text(text)))) = timeout(SYNC, socket.recv()).await else {
        return;
    };
    let Ok(Message::Request(req)) = serde_json::from_str(&text) else {
        return;
    };
    let (send_action, mut actions) = mpsc::channel(1);
    let session = async {
        if req.method != SessionHello::NAME {
            return None;
        }
        let hello = methods::request_params::<SessionHello>(&req).ok()?;
        let welcome = authenticate(&hello, &pc, &hub, lease.as_ref())?;
        if let (Some(s), Some(lease)) = (&hub.security, &lease) {
            s.seen(&lease.device.id, &hello.node_version, started.elapsed())
                .await
                .ok()?;
        }
        let response = methods::respond::<SessionHello>(req.id.clone(), &welcome).ok()?;
        let mut registry = pc.registry.lock().await;
        if registry.peers.contains_key(&hello.kind) {
            return None;
        }
        registry.peers.insert(
            hello.kind.clone(),
            Peer {
                catalog: hello.capabilities.clone(),
                actions: hello
                    .capabilities
                    .actions
                    .into_iter()
                    .map(|a| a.id)
                    .collect(),
                entries: None,
                send: send_action,
            },
        );
        let fields = hello
            .capabilities
            .state
            .into_iter()
            .map(|key| key.key)
            .collect();
        Some((hello.kind, fields, response))
    }
    .await;
    let Some((name, fields, response)) = session else {
        let error = ErrorObject::unauthorized("invalid agent session");
        let _ = send(
            &mut socket,
            Message::Response(Response::failure(Some(req.id), error)),
        )
        .await;
        return;
    };
    if send(&mut socket, Message::Response(response))
        .await
        .is_some()
    {
        let mut session = Session {
            name: &name,
            pc: &pc,
            hub: &hub,
            fields,
            state: Entries::new(),
            tracker: SequenceTracker::new(),
            sync_id: 0,
            sync_deadline: None,
            inflight: None,
        };
        if let Some(lease) = &mut lease {
            tokio::select! {
                biased;
                ()=lease.invalidated()=>{},
                _=session.run(&mut socket,&mut actions)=>{},
            }
        } else {
            let _ = session.run(&mut socket, &mut actions).await;
        }
    }
    // Close the queue before failing its last request, including any queued but
    // not yet transmitted press. No other session can take this machine's name.
    actions.close();
    pc.transition(
        &name,
        ActionPhase::Failed {
            reason: "agent disconnected".into(),
        },
        &hub,
    )
    .await;
    let mut registry = pc.registry.lock().await;
    registry.peers.remove(&name);
    registry.refresh(&pc.group);
}

struct Inflight {
    id: String,
    deadline: Instant,
    acknowledged: bool,
    phase: Option<ActionPhase>,
}

struct Session<'a> {
    name: &'a str,
    pc: &'a Pc,
    hub: &'a AppState,
    fields: HashSet<String>,
    tracker: SequenceTracker,
    state: Entries,
    sync_id: i64,
    sync_deadline: Option<Instant>,
    inflight: Option<Inflight>,
}

impl Session<'_> {
    async fn sync(&mut self, socket: &mut WebSocket) -> Option<()> {
        self.sync_id += 1;
        self.sync_deadline = Some(Instant::now() + SYNC);
        let params = SnapshotRequest {
            stream: self.name.into(),
        };
        let request =
            methods::request::<StateSnapshotMethod>(RequestId::Number(self.sync_id), &params)
                .ok()?;
        send(socket, Message::Request(request)).await
    }

    fn valid(&self, entries: &Entries) -> bool {
        entries.iter().all(|(key, value)| {
            if !self.fields.contains(key) {
                return false;
            }
            let StateValue::Known(v) = value else {
                return true;
            };
            match key.as_str() {
                "volume" => v.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)),
                "muted" | "audio_monitor" | "audio_mic" => v.is_boolean(),
                "cache_bytes" => v.as_u64().is_some_and(|n| n <= MAX_SEQUENCE),
                "focused_app" => v.is_null() || v.as_str().is_some_and(|s| s.len() <= 1024),
                "os" => v.as_str().is_some_and(|s| s.len() <= 64),
                "obs.online" | "obs.streaming" | "obs.recording" | "obs.muted" => v.is_boolean(),
                "obs.scene" | "obs.scenes" => v.as_str().is_some_and(|s| s.len() <= 20 * 1024),
                _ => false,
            }
        })
    }

    async fn run(
        &mut self,
        socket: &mut WebSocket,
        actions: &mut mpsc::Receiver<ActionInvoke>,
    ) -> Option<()> {
        self.sync(socket).await?;
        loop {
            let deadline = self
                .sync_deadline
                .into_iter()
                .chain(self.inflight.as_ref().map(|a| a.deadline))
                .min();
            tokio::select! {
                _ = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => return None,
                frame = socket.recv() => {
                    let text = match frame?.ok()? {
                        Frame::Text(text) => text,
                        Frame::Ping(_) | Frame::Pong(_) => continue,
                        _ => return None,
                    };
                    self.receive(socket,serde_json::from_str(&text).ok()?).await?;
                }
                command = actions.recv(), if self.inflight.is_none() => {
                    let command = command?;
                    let id = command.invocation.to_string();
                    let request = methods::request::<ActionInvokeMethod>(RequestId::String(id.clone()),&command).ok()?;
                    send(socket,Message::Request(request)).await?;
                    let limit=if command.action=="audio.play" {Duration::from_secs(100)} else {ACTION};
                    self.inflight = Some(Inflight { id, deadline:Instant::now()+limit, acknowledged:false, phase:None });
                }
            }
        }
    }

    async fn receive(&mut self, socket: &mut WebSocket, message: Message) -> Option<()> {
        match message {
            Message::Response(r)
                if self.sync_deadline.is_some()
                    && r.id == Some(RequestId::Number(self.sync_id)) =>
            {
                let snapshot = methods::response_result::<StateSnapshotMethod>(&r).ok()?;
                if snapshot.stream.as_str() != self.name
                    || snapshot.seq > MAX_SEQUENCE
                    || !self.valid(&snapshot.entries)
                {
                    return None;
                }
                self.sync_deadline = None;
                self.tracker.on_snapshot(snapshot.seq);
                self.state = snapshot.entries;
                self.pc.update(self.name, Some(self.state.clone())).await;
            }
            Message::Notification(n) if n.method == StateDeltaNotification::NAME => {
                let delta = methods::notification_params::<StateDeltaNotification>(&n).ok()?;
                if delta.stream.as_str() != self.name
                    || delta.seq > MAX_SEQUENCE
                    || !self.valid(&delta.changes)
                {
                    return None;
                }
                match self.tracker.on_delta(delta.seq) {
                    DeltaVerdict::Apply => {
                        self.state.extend(delta.changes);
                        self.pc.update(self.name, Some(self.state.clone())).await;
                    }
                    DeltaVerdict::Gap { .. } => {
                        self.pc.update(self.name, None).await;
                        self.sync(socket).await?;
                    }
                    DeltaVerdict::Stale | DeltaVerdict::AwaitingSnapshot => {}
                }
            }
            Message::Response(r) => {
                let current = self.inflight.as_mut()?;
                if current.acknowledged || r.id != Some(RequestId::String(current.id.clone())) {
                    return None;
                }
                match methods::response_result::<ActionInvokeMethod>(&r) {
                    Ok(ack) if ack.invocation.as_str() == current.id => current.acknowledged = true,
                    Ok(_) => return None,
                    Err(_) => {
                        self.pc
                            .transition(
                                self.name,
                                ActionPhase::Failed {
                                    reason: "agent rejected action".into(),
                                },
                                self.hub,
                            )
                            .await;
                        self.inflight = None;
                    }
                }
            }
            Message::Notification(n) if n.method == ActionLifecycleNotification::NAME => {
                let event = methods::notification_params::<ActionLifecycleNotification>(&n).ok()?;
                let current = self.inflight.as_mut()?;
                if !current.acknowledged
                    || event.invocation.as_str() != current.id
                    || !current
                        .phase
                        .as_ref()
                        .map_or(event.phase == ActionPhase::Accepted, |p| {
                            p.can_transition_to(&event.phase)
                        })
                {
                    return None;
                }
                let phase = match event.phase {
                    ActionPhase::Failed { .. } => ActionPhase::Failed {
                        reason: "action failed; check the PC tray".into(),
                    },
                    other => other,
                };
                current.phase = Some(phase.clone());
                if phase.is_terminal() {
                    self.inflight = None;
                }
                self.pc.transition(self.name, phase, self.hub).await;
            }
            _ => return None,
        }
        Some(())
    }
}
