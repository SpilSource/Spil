use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use axum::extract::ws::{Message as Frame, WebSocket};
use spil_protocol::{
    ActionPhase, Capabilities, DeltaVerdict, InvocationId, Message, RequestId, RpcMethod,
    RpcNotification, SequenceTracker, SnapshotRequest, StateType, StateValue, StreamId,
    jsonrpc::ResponsePayload,
    methods::{
        self, ActionInvokeMethod, ActionLifecycleNotification, EventEmit, StateDeltaNotification,
        StateSnapshotMethod,
    },
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep_until, timeout_at},
};

use super::{Entries, Live, Request};
use crate::state::MAX_SEQUENCE;

const MAX_BYTES: usize = 256 * 1024;
const MAX_INVOCATIONS: usize = 65_536;
const SYNC: Duration = Duration::from_secs(10);
const ACTION: Duration = Duration::from_secs(30);

pub(super) async fn serve(
    mut socket: WebSocket,
    id: String,
    caps: Capabilities,
    mut actions: mpsc::Receiver<Request>,
    state: watch::Sender<Live>,
    last_event: watch::Sender<Option<String>>,
) {
    let mut session = Session {
        events: caps.events.into_iter().map(|e| e.id).collect(),
        last_event,
        stream: id.into(),
        fields: caps.state.into_iter().map(|s| (s.key, s.ty)).collect(),
        allowed: caps.actions.into_iter().map(|a| a.id).collect(),
        state,
        tracker: SequenceTracker::new(),
        sync_id: 0,
        sync_deadline: None,
        inflight: None,
    };
    let _ = session.run(&mut socket, &mut actions).await;
}

struct Session {
    events: HashSet<String>,
    last_event: watch::Sender<Option<String>>,
    stream: StreamId,
    fields: HashMap<String, StateType>,
    allowed: HashSet<String>,
    state: watch::Sender<Live>,
    tracker: SequenceTracker,
    sync_id: i64,
    sync_deadline: Option<Instant>,
    inflight: Option<Inflight>,
}

struct Inflight {
    id: InvocationId,
    reply: oneshot::Sender<ActionPhase>,
    deadline: Instant,
    acknowledged: bool,
    phase: Option<ActionPhase>,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Also runs when the owner cancels this future during reconfiguration.
        self.state.send_replace(None);
    }
}

fn accepts(ty: &StateType, value: &StateValue) -> bool {
    let StateValue::Known(v) = value else {
        return true;
    };
    match ty {
        StateType::Bool => v.is_boolean(),
        StateType::Number { min, max, .. } => v
            .as_f64()
            .is_some_and(|n| min.is_none_or(|lo| n >= lo) && max.is_none_or(|hi| n <= hi)),
        StateType::String => v.is_string(),
        StateType::Enum { values } => v
            .as_str()
            .is_some_and(|s| values.iter().any(|item| item == s)),
        StateType::Entity { domain } => v.as_str().is_some_and(|s| {
            !s.is_empty()
                && domain.as_deref().is_none_or(|d| {
                    s.split_once('.')
                        .is_some_and(|(prefix, name)| prefix == d && !name.is_empty())
                })
        }),
    }
}

impl Session {
    fn deadline(&self) -> Option<Instant> {
        self.sync_deadline
            .into_iter()
            .chain(self.inflight.as_ref().map(|a| a.deadline))
            .min()
    }

    async fn request<M: RpcMethod>(
        &self,
        socket: &mut WebSocket,
        id: RequestId,
        params: &M::Params,
    ) -> Option<()> {
        let request = methods::request::<M>(id, params).ok()?;
        let text = serde_json::to_string(&request).ok()?;
        if text.len() > MAX_BYTES {
            return None;
        }
        let deadline = self
            .deadline()?
            .min(Instant::now() + Duration::from_secs(5));
        timeout_at(deadline, socket.send(Frame::Text(text.into())))
            .await
            .ok()?
            .ok()
    }

    async fn run(
        &mut self,
        socket: &mut WebSocket,
        actions: &mut mpsc::Receiver<Request>,
    ) -> Option<()> {
        let mut sent = HashSet::new();
        loop {
            if self.tracker.last_seq().is_none() && self.sync_deadline.is_none() {
                self.sync_id = self.sync_id.checked_add(1)?;
                self.sync_deadline = Some(Instant::now() + SYNC);
                let params = SnapshotRequest {
                    stream: self.stream.clone(),
                };
                self.request::<StateSnapshotMethod>(
                    socket,
                    RequestId::Number(self.sync_id),
                    &params,
                )
                .await?;
            }
            let deadline = self.deadline();
            tokio::select! {
                _ = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => return None,
                frame = socket.recv() => {
                    match frame?.ok()? {
                        Frame::Text(text) if text.len() <= MAX_BYTES => {
                            self.receive(serde_json::from_str(&text).ok()?)?;
                        }
                        Frame::Ping(_) | Frame::Pong(_) => {}
                        _ => return None,
                    }
                }
                command = actions.recv(), if self.inflight.is_none() || self.sync_deadline.is_some() => {
                    let (command, reply) = command?;
                    let invocation = command.invocation.as_str();
                    if reply.is_closed()
                        || self.sync_deadline.is_some()
                        || !self.allowed.contains(&command.action)
                        || !(1..=256).contains(&invocation.len())
                    {
                        continue;
                    }
                    // End this session rather than evict IDs that could be replayed.
                    if sent.len() >= MAX_INVOCATIONS {
                        return None;
                    }
                    if !sent.insert(command.invocation.clone()) {
                        continue;
                    }
                    let id = RequestId::String(invocation.into());
                    self.inflight = Some(Inflight {
                        id: command.invocation.clone(),
                        reply,
                        deadline: Instant::now() + ACTION,
                        acknowledged: false,
                        phase: None,
                    });
                    self.request::<ActionInvokeMethod>(socket, id, &command).await?;
                }
            }
        }
    }

    fn validate(&self, stream: &StreamId, seq: u64, entries: &Entries) -> Option<()> {
        // Hello bounds the unique field declarations, including their key lengths.
        (stream == &self.stream
            && seq <= MAX_SEQUENCE
            && entries.len() <= self.fields.len()
            && entries
                .iter()
                .all(|(key, value)| self.fields.get(key).is_some_and(|ty| accepts(ty, value))))
        .then_some(())
    }

    fn publish(&self, entries: Entries) -> Option<()> {
        // Individually small deltas must not grow the live map beyond a snapshot.
        if serde_json::to_vec(&entries).ok()?.len() > MAX_BYTES {
            return None;
        }
        if self.state.borrow().as_deref() != Some(&entries) {
            self.state.send(Some(Arc::new(entries))).ok()?;
        }
        Some(())
    }

    fn receive(&mut self, message: Message) -> Option<()> {
        match message {
            Message::Response(r)
                if self.sync_deadline.is_some()
                    && r.id == Some(RequestId::Number(self.sync_id)) =>
            {
                let snapshot = methods::response_result::<StateSnapshotMethod>(&r).ok()?;
                self.validate(&snapshot.stream, snapshot.seq, &snapshot.entries)?;
                self.sync_deadline = None;
                self.tracker.on_snapshot(snapshot.seq);
                self.publish(snapshot.entries)?;
            }
            Message::Notification(n) if n.method == EventEmit::NAME => {
                let emitted = methods::notification_params::<EventEmit>(&n).ok()?;
                if !self.events.contains(&emitted.event) {
                    return None;
                }
                // Event payloads can be private. Retain only the declared name
                // for this connection, and never replay events after a gap.
                if self.tracker.last_seq().is_some() {
                    self.last_event.send_replace(Some(emitted.event));
                }
            }
            Message::Notification(n) if n.method == StateDeltaNotification::NAME => {
                let delta = methods::notification_params::<StateDeltaNotification>(&n).ok()?;
                self.validate(&delta.stream, delta.seq, &delta.changes)?;
                match self.tracker.on_delta(delta.seq) {
                    DeltaVerdict::Apply => {
                        let mut entries = self.state.borrow().as_deref()?.clone();
                        entries.extend(delta.changes);
                        self.publish(entries)?;
                    }
                    DeltaVerdict::Gap { .. } => self.state.send(None).ok()?,
                    DeltaVerdict::AwaitingSnapshot | DeltaVerdict::Stale => {}
                }
            }
            Message::Response(r) => {
                let current = self.inflight.as_mut()?;
                if current.acknowledged || r.id != Some(RequestId::String(current.id.to_string())) {
                    return None;
                }
                if matches!(r.payload, ResponsePayload::Error(_)) {
                    self.finish(ActionPhase::Failed {
                        reason: "connector rejected action".into(),
                    })?;
                } else {
                    let ack = methods::response_result::<ActionInvokeMethod>(&r).ok()?;
                    if ack.invocation != current.id {
                        return None;
                    }
                    current.acknowledged = true;
                }
            }
            Message::Notification(n) if n.method == ActionLifecycleNotification::NAME => {
                let event = methods::notification_params::<ActionLifecycleNotification>(&n).ok()?;
                let current = self.inflight.as_mut()?;
                if !current.acknowledged
                    || current.id != event.invocation
                    || !current
                        .phase
                        .as_ref()
                        .map_or(event.phase == ActionPhase::Accepted, |p| {
                            p.can_transition_to(&event.phase)
                        })
                {
                    return None;
                }
                match event.phase {
                    ActionPhase::Done => self.finish(ActionPhase::Done)?,
                    ActionPhase::Failed { .. } => self.finish(ActionPhase::Failed {
                        reason: "connector action failed".into(),
                    })?,
                    progress => current.phase = Some(progress),
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn finish(&mut self, phase: ActionPhase) -> Option<()> {
        let _ = self.inflight.take()?.reply.send(phase);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, extract::ws::WebSocketUpgrade, routing::get};
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use spil_protocol::{ActionInvoke, ActionPhase, StateValue};
    use std::time::Duration;
    use tokio::{net::TcpListener, sync::oneshot, time::timeout};
    use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

    struct Peer {
        socket: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
        state: watch::Receiver<Live>,
        actions: mpsc::Sender<Request>,
    }

    impl Peer {
        async fn connect() -> Self {
            let (send, mut sockets) = mpsc::channel(1);
            let router = Router::new().route(
                "/",
                get(move |ws: WebSocketUpgrade| async move {
                    ws.on_upgrade(move |socket| async move { send.send(socket).await.unwrap() })
                }),
            );
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(axum::serve(listener, router).into_future());
            let (socket, _) = connect_async(format!("ws://{addr}/")).await.unwrap();
            let hub = sockets.recv().await.unwrap();
            server.abort();
            let (actions, queue) = mpsc::channel(1);
            let (updates, state) = watch::channel(None);
            let caps = serde_json::from_value(json!({
                "actions":[{"id":"toggle","title":"Toggle","params_schema":{},"side_effect":"none"}],
                "state":[
                    {"key":"lamp.on","ty":{"type":"bool"}},
                    {"key":"a","ty":{"type":"string"}},
                    {"key":"b","ty":{"type":"string"}}
                ]
            })).unwrap();
            tokio::spawn(serve(
                hub,
                "desk".into(),
                caps,
                queue,
                updates,
                watch::Sender::new(None),
            ));
            Self {
                socket,
                state,
                actions,
            }
        }

        async fn next(&mut self) -> Value {
            let frame = timeout(Duration::from_secs(2), self.socket.next())
                .await
                .unwrap();
            assert!(
                matches!(frame, Some(Ok(Message::Text(_)))),
                "expected RPC text, got {frame:?}"
            );
            serde_json::from_str(frame.unwrap().unwrap().to_text().unwrap()).unwrap()
        }

        async fn send(&mut self, rpc: Value) {
            self.socket
                .send(Message::Text(rpc.to_string().into()))
                .await
                .unwrap();
        }

        async fn update(&mut self) -> Live {
            timeout(Duration::from_secs(2), self.state.changed())
                .await
                .unwrap()
                .unwrap();
            self.state.borrow_and_update().clone()
        }

        async fn snapshot(&mut self, seq: u64) -> Value {
            let req = self.next().await;
            assert_eq!(req["method"], "state.snapshot");
            assert_eq!(req["params"]["stream"], "desk");
            self.send(json!({"jsonrpc":"2.0","id":req["id"],"result":{
                "stream":"desk","seq":seq,"entries":{"lamp.on":{"status":"known","value":false}}
            }}))
            .await;
            assert_eq!(
                self.update().await.unwrap()["lamp.on"],
                StateValue::Known(json!(false))
            );
            req["id"].clone()
        }

        async fn delta(&mut self, seq: u64, changes: Value) {
            self.send(json!({"jsonrpc":"2.0","method":"state.delta","params":{
                "stream":"desk","seq":seq,"changes":changes
            }}))
            .await;
        }

        async fn invoke(&mut self) -> oneshot::Receiver<ActionPhase> {
            let (tx, rx) = oneshot::channel();
            let command = ActionInvoke {
                invocation: "i".into(),
                action: "toggle".into(),
                params: json!({}),
            };
            self.actions.send((command.clone(), tx)).await.unwrap();
            let req = self.next().await;
            assert_eq!(req["method"], "action.invoke");
            assert_eq!(req["params"], json!(command));
            self.send(json!({"jsonrpc":"2.0","id":req["id"],"result":{"invocation":"i"}}))
                .await;
            rx
        }

        async fn phase(&mut self, phase: Value) {
            self.send(
                json!({"jsonrpc":"2.0","method":"action.lifecycle","params":{
                    "invocation":"i","phase":phase
                }}),
            )
            .await;
        }

        async fn disconnected(&mut self) {
            timeout(Duration::from_secs(2), self.actions.closed())
                .await
                .unwrap();
            assert!(self.state.borrow().is_none());
        }
    }

    #[tokio::test]
    async fn stale_deltas_are_ignored_and_a_gap_requires_one_new_snapshot() {
        let mut peer = Peer::connect().await;
        let first = peer.snapshot(4).await;
        peer.delta(4, json!({"lamp.on":{"status":"unknown"}})).await;
        peer.delta(5, json!({"a":{"status":"unknown"}})).await;
        let values = peer.update().await.unwrap();
        assert_eq!(values["lamp.on"], StateValue::Known(json!(false)));
        assert_eq!(values["a"], StateValue::Unknown);
        peer.delta(7, json!({})).await;
        assert!(peer.update().await.is_none());
        peer.delta(8, json!({})).await;
        assert_ne!(peer.snapshot(9).await, first);
        assert!(!peer.state.borrow().as_ref().unwrap().contains_key("a"));
        let _pending = peer.invoke().await;
    }

    #[tokio::test]
    async fn accepts_progress_and_state_during_an_action_and_returns_only_terminal_status() {
        let mut peer = Peer::connect().await;
        peer.snapshot(0).await;
        let mut reply = peer.invoke().await;
        peer.phase(json!({"type":"accepted"})).await;
        peer.phase(json!({"type":"running"})).await;
        peer.delta(1, json!({"lamp.on":{"status":"known","value":true}}))
            .await;
        assert_eq!(
            peer.update().await.unwrap()["lamp.on"],
            StateValue::Known(json!(true))
        );
        assert_eq!(reply.try_recv(), Err(oneshot::error::TryRecvError::Empty));
        peer.phase(json!({"type":"done"})).await;
        assert_eq!(
            timeout(Duration::from_secs(2), reply)
                .await
                .unwrap()
                .unwrap(),
            ActionPhase::Done
        );
    }

    #[tokio::test]
    async fn invalid_lifecycle_or_disconnect_drops_the_inflight_reply() {
        for close in [false, true] {
            let mut peer = Peer::connect().await;
            peer.snapshot(0).await;
            let reply = peer.invoke().await;
            if close {
                peer.socket.close(None).await.unwrap();
            } else {
                peer.phase(json!({"type":"done"})).await;
            }
            peer.disconnected().await;
            assert!(reply.await.is_err());
        }
    }

    #[tokio::test]
    async fn refuses_undeclared_mistyped_or_out_of_range_deltas() {
        for (seq, changes) in [
            (1, json!({"desk.lamp.on":{"status":"unknown"}})),
            (1, json!({"lamp.on":{"status":"known","value":"no"}})),
            (1 << 53, json!({})),
        ] {
            let mut peer = Peer::connect().await;
            peer.snapshot(0).await;
            peer.delta(seq, changes).await;
            peer.disconnected().await;
        }
    }

    #[tokio::test]
    async fn bounds_the_whole_state_across_individually_small_deltas() {
        let mut peer = Peer::connect().await;
        peer.snapshot(0).await;
        let value = json!({"status":"known","value":"x".repeat(131072)});
        peer.delta(1, json!({"a": value})).await;
        assert!(peer.update().await.is_some());
        peer.delta(2, json!({"b": value})).await;
        peer.disconnected().await;
    }

    #[tokio::test]
    async fn an_unanswered_snapshot_expires() {
        let mut peer = Peer::connect().await;
        assert_eq!(peer.next().await["method"], "state.snapshot");
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(11)).await;
        peer.disconnected().await;
    }

    #[tokio::test]
    async fn a_wrong_stream_cannot_publish() {
        let mut peer = Peer::connect().await;
        let req = peer.next().await;
        peer.send(json!({"jsonrpc":"2.0","id":req["id"],"result":{
            "stream":"someone-else","seq":0,"entries":{}
        }}))
        .await;
        peer.disconnected().await;
    }

    #[tokio::test]
    async fn an_ack_does_not_remove_the_action_deadline() {
        let mut peer = Peer::connect().await;
        peer.snapshot(0).await;
        let pending = peer.invoke().await;
        peer.phase(json!({"type":"accepted"})).await;
        peer.delta(1, json!({"a":{"status":"unknown"}})).await;
        assert!(peer.update().await.is_some());
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(31)).await;
        peer.disconnected().await;
        assert!(pending.await.is_err());
    }

    #[tokio::test]
    async fn a_failed_invocation_cannot_be_replayed_after_resync() {
        let mut peer = Peer::connect().await;
        peer.snapshot(0).await;
        let pending = peer.invoke().await;
        peer.phase(json!({"type":"accepted"})).await;
        peer.phase(json!({"type":"failed","reason":"private detail"}))
            .await;
        assert!(
            matches!(pending.await, Ok(ActionPhase::Failed {reason}) if !reason.contains("private detail"))
        );
        peer.delta(2, json!({})).await;
        assert!(peer.update().await.is_none());
        peer.snapshot(3).await;
        let (reply, result) = oneshot::channel();
        let duplicate = ActionInvoke {
            invocation: "i".into(),
            action: "toggle".into(),
            params: json!({}),
        };
        peer.actions.send((duplicate, reply)).await.unwrap();
        let rejected = tokio::select! {
            outcome = result => outcome.is_err(),
            _ = peer.next() => false,
        };
        assert!(rejected, "the failed invocation was sent twice");
    }
}
