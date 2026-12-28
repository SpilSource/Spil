use std::{collections::VecDeque, future::pending, time::Duration};

use futures_util::{StreamExt, future::BoxFuture, stream::FuturesUnordered};
use spil_protocol::{
    ActionAck, ActionInvoke, ActionLifecycle, ActionPhase, Capabilities, ConnectorEvent,
    ErrorObject, InvocationId, Message, Request, RequestId, Response, RpcMethod, StateDelta,
    StateSnapshot, StateValue,
    jsonrpc::code,
    methods::{
        self, ActionInvokeMethod, ActionLifecycleNotification, CatalogSearch, EventEmit,
        StateDeltaNotification, StateSnapshotMethod,
    },
};
use tokio::{
    sync::{broadcast, oneshot},
    time::{Instant, sleep, sleep_until, timeout},
};

use super::{ClientError, Frame, HANDSHAKE_TIMEOUT, Socket, receive, send, write};
use crate::{Connector, StateReceiver};

const KEEPALIVE: Duration = Duration::from_secs(30);
const MAX_PENDING: usize = 8;
const MAX_RECENT: usize = 4096;

struct Session<'a> {
    connector: &'a dyn Connector,
    capabilities: &'a Capabilities,
    recent: &'a mut VecDeque<InvocationId>,
    pending: FuturesUnordered<BoxFuture<'static, ActionLifecycle>>,
    state: StateReceiver,
    events: Option<broadcast::Receiver<ConnectorEvent>>,
    snapshot: StateSnapshot,
    subscribed: bool,
}

pub(super) async fn serve(
    socket: &mut Socket,
    connector: &dyn Connector,
    capabilities: &Capabilities,
    recent: &mut VecDeque<InvocationId>,
) -> Result<(), ClientError> {
    let mut session = Session {
        connector,
        capabilities,
        recent,
        pending: FuturesUnordered::new(),
        state: connector.state(),
        events: None,
        snapshot: StateSnapshot {
            stream: connector.id().into(),
            seq: 0,
            entries: Default::default(),
        },
        subscribed: false,
    };
    let deadline = sleep(HANDSHAKE_TIMEOUT);
    tokio::pin!(deadline);
    let mut last_frame = Instant::now();
    let mut ping = false;
    loop {
        tokio::select! {
            _ = &mut deadline, if !session.subscribed => return Err(ClientError::Disconnected),
            _ = sleep_until(last_frame + if ping { KEEPALIVE * 2 } else { KEEPALIVE }) => {
                if ping { return Err(ClientError::Disconnected); }
                write(socket, Frame::Ping(Default::default())).await?;
                ping = true;
            }
            incoming = receive(socket) => {
                last_frame = Instant::now();
                ping = false;
                if let Some(Message::Request(request)) = incoming? {
                    session.request(socket, request).await?;
                }
            }
            changed = session.state.changed(), if session.subscribed => {
                changed.map_err(|_| ClientError::Stopped)?;
                session.publish(socket, None).await?;
            }
            event = next_event(&mut session.events) => {
                if session.capabilities.events.iter().any(|decl| decl.id == event.event) {
                    send(socket, &methods::notification::<EventEmit>(&event)?).await?;
                }
            }
            Some(result) = session.pending.next() => {
                lifecycle(socket, &result).await?;
            }
        }
    }
}

async fn next_event(events: &mut Option<broadcast::Receiver<ConnectorEvent>>) -> ConnectorEvent {
    while let Some(rx) = events {
        match rx.recv().await {
            Ok(event) => return event,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => *events = None,
        }
    }
    pending().await
}

impl Session<'_> {
    async fn request(&mut self, socket: &mut Socket, req: Request) -> Result<(), ClientError> {
        let error = match req.method.as_str() {
            StateSnapshotMethod::NAME => {
                if methods::request_params::<StateSnapshotMethod>(&req)
                    .is_ok_and(|p| p.stream == self.snapshot.stream)
                {
                    return self.publish(socket, Some(req.id)).await;
                }
                ErrorObject::invalid_params("invalid stream")
            }
            CatalogSearch::NAME => {
                if let Ok(query) = methods::request_params::<CatalogSearch>(&req)
                    && let Ok(page) = self.connector.search(&query)
                {
                    return send(socket, &methods::respond::<CatalogSearch>(req.id, &page)?).await;
                }
                ErrorObject::invalid_params("invalid catalog query")
            }
            ActionInvokeMethod::NAME if !self.subscribed => {
                ErrorObject::new(code::HANDSHAKE_REQUIRED, "request a snapshot first")
            }
            ActionInvokeMethod::NAME => match methods::request_params::<ActionInvokeMethod>(&req) {
                Ok(action) if self.recent.contains(&action.invocation) => {
                    ErrorObject::invalid_request("duplicate invocation")
                }
                Ok(action) if (1..=256).contains(&action.invocation.as_str().len()) => {
                    return self.invoke(socket, req.id, action).await;
                }
                _ => ErrorObject::invalid_params("invalid invocation"),
            },
            _ => ErrorObject::new(code::METHOD_NOT_FOUND, "unknown method"),
        };
        send(socket, &Response::failure(Some(req.id), error)).await
    }

    async fn publish(
        &mut self,
        socket: &mut Socket,
        request: Option<RequestId>,
    ) -> Result<(), ClientError> {
        // Mark exactly the image used for this snapshot as seen. A write racing
        // the response will wake `changed()` and become the next delta.
        let image = self.state.borrow_and_update().clone();
        let entries = match image {
            Some(entries) => entries.as_ref().clone(),
            None => self
                .capabilities
                .state
                .iter()
                .map(|s| (s.key.clone(), StateValue::Unknown))
                .collect(),
        };
        let changed = self.snapshot.entries != entries;
        if self.subscribed && changed {
            if self.snapshot.seq >= (1 << 53) - 1 {
                return Err(ClientError::Disconnected);
            }
            self.snapshot.seq += 1;
        }
        let old = std::mem::replace(&mut self.snapshot.entries, entries);
        if let Some(id) = request {
            if !self.subscribed {
                self.events = self.connector.events();
                self.subscribed = true;
            }
            send(
                socket,
                &methods::respond::<StateSnapshotMethod>(id, &self.snapshot)?,
            )
            .await?;
        } else if changed {
            let mut delta = StateDelta {
                stream: self.snapshot.stream.clone(),
                seq: self.snapshot.seq,
                changes: Default::default(),
            };
            for (key, value) in &self.snapshot.entries {
                if old.get(key) != Some(value) {
                    delta.changes.insert(key.clone(), value.clone());
                }
            }
            for key in old.into_keys() {
                if !self.snapshot.entries.contains_key(&key) {
                    delta.changes.insert(key, StateValue::Unknown);
                }
            }
            send(
                socket,
                &methods::notification::<StateDeltaNotification>(&delta)?,
            )
            .await?;
        }
        Ok(())
    }

    async fn invoke(
        &mut self,
        socket: &mut Socket,
        id: RequestId,
        action: ActionInvoke,
    ) -> Result<(), ClientError> {
        let invocation = action.invocation.clone();
        if self.recent.len() == MAX_RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(invocation.clone());
        let ack = ActionAck {
            invocation: invocation.clone(),
        };
        send(socket, &methods::respond::<ActionInvokeMethod>(id, &ack)?).await?;
        let mut event = ActionLifecycle {
            invocation,
            phase: ActionPhase::Accepted,
            at_ms: None,
        };
        lifecycle(socket, &event).await?;
        let sender = self.connector.actions();
        let Some(permit) = sender
            .try_reserve()
            .ok()
            .filter(|_| self.pending.len() < MAX_PENDING && self.state.borrow().is_some())
        else {
            event.phase = ActionPhase::Failed {
                reason: "connector unavailable".into(),
            };
            return lifecycle(socket, &event).await;
        };
        event.phase = ActionPhase::Running;
        lifecycle(socket, &event).await?;
        let (reply, result) = oneshot::channel();
        permit.send((action, reply));
        self.pending.push(Box::pin(async move {
            // Never forward untrusted worker failure text or retry a timed-out action.
            event.phase = match timeout(Duration::from_secs(30), result).await {
                Ok(Ok(ActionPhase::Done)) => ActionPhase::Done,
                _ => ActionPhase::Failed {
                    reason: "connector action failed".into(),
                },
            };
            event
        }));
        Ok(())
    }
}

async fn lifecycle(socket: &mut Socket, event: &ActionLifecycle) -> Result<(), ClientError> {
    send(
        socket,
        &methods::notification::<ActionLifecycleNotification>(event)?,
    )
    .await
}
