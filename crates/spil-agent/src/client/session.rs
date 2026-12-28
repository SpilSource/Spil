use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Result, bail, ensure};
use spil_agent_core::{AgentError, PreparedAction};
use spil_protocol::{
    ActionAck, ActionInvoke, ActionLifecycle, ActionPhase, ErrorObject, InvocationId, Message,
    Request, RequestId, Response, RpcMethod, StateDelta, StateSnapshot, StateValue,
    jsonrpc::code,
    methods::{
        self, ActionInvokeMethod, ActionLifecycleNotification, StateDeltaNotification,
        StateSnapshotMethod,
    },
};
use tokio::{
    sync::OwnedSemaphorePermit,
    task::{JoinSet, spawn_blocking},
    time::{MissedTickBehavior, interval, sleep},
};

use super::{Assets, Socket, Workers, receive, send};

pub(super) type Entries = BTreeMap<String, StateValue>;

struct Session<'a> {
    workers: &'a Workers,
    snapshot: StateSnapshot,
    subscribed: bool,
    pending: Option<RequestId>,
    samples: JoinSet<Entries>,
    actions: JoinSet<(InvocationId, ActionPhase, Arc<OwnedSemaphorePermit>)>,
}

pub(super) async fn serve(socket: &mut Socket, machine: &str, workers: &Workers) -> Result<()> {
    let mut prefetch = JoinSet::new();
    if let Some(assets) = workers.assets.clone() {
        prefetch.spawn(async move { assets.sync().await });
    }
    let mut session = Session {
        workers,
        snapshot: StateSnapshot {
            stream: machine.into(),
            seq: 0,
            entries: Entries::new(),
        },
        subscribed: false,
        pending: None,
        samples: JoinSet::new(),
        actions: JoinSet::new(),
    };
    let deadline = sleep(Duration::from_secs(10));
    tokio::pin!(deadline);
    let mut poll = interval(Duration::from_millis(500));
    poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = &mut deadline, if !session.subscribed => bail!("snapshot timed out"),
            incoming = receive(socket) => {
                let Message::Request(request) = incoming? else { continue };
                session.request(socket, request).await?;
            }
            _ = poll.tick(), if session.subscribed || session.pending.is_some() => session.sample(),
            Some(result) = session.samples.join_next() => session.publish(socket, result?).await?,
            Some(result) = session.actions.join_next() => {
                let (invocation, phase, _permit) = result?;
                lifecycle(socket, &invocation, phase).await?;
            }
        }
    }
}

impl Session<'_> {
    async fn request(&mut self, socket: &mut Socket, request: Request) -> Result<()> {
        let error = match request.method.as_str() {
            StateSnapshotMethod::NAME => {
                let params = methods::request_params::<StateSnapshotMethod>(&request);
                if !params.is_ok_and(|p| p.stream == self.snapshot.stream) {
                    ErrorObject::invalid_params("invalid stream")
                } else if self.pending.is_some() {
                    ErrorObject::invalid_request("snapshot already pending")
                } else {
                    self.pending = Some(request.id);
                    self.sample();
                    return Ok(());
                }
            }
            ActionInvokeMethod::NAME if !self.subscribed => {
                ErrorObject::new(code::HANDSHAKE_REQUIRED, "request a snapshot first")
            }
            ActionInvokeMethod::NAME => {
                match methods::request_params::<ActionInvokeMethod>(&request) {
                    Ok(action) => return self.invoke(socket, request.id, action).await,
                    Err(_) => ErrorObject::invalid_params("invalid invocation"),
                }
            }
            _ => ErrorObject::new(code::METHOD_NOT_FOUND, "unknown method"),
        };
        send(socket, &Response::failure(Some(request.id), error)).await
    }

    fn sample(&mut self) {
        if self.samples.is_empty()
            && let Ok(permit) = self.workers.poll.clone().try_acquire_owned()
        {
            let agent = self.workers.agent.clone();
            let assets = self.workers.assets.clone();
            self.samples.spawn_blocking(move || {
                let _permit = permit;
                agent.entries_with_cache(assets.map_or(0, |assets| assets.bytes()))
            });
        }
    }

    async fn publish(&mut self, socket: &mut Socket, mut entries: Entries) -> Result<()> {
        if let Some(obs) = &self.workers.obs {
            obs.extend(&mut entries)
        }
        let changed = self.snapshot.entries != entries;
        if self.subscribed && changed {
            ensure!(
                self.snapshot.seq < (1 << 53) - 1,
                "state sequence exhausted"
            );
            self.snapshot.seq += 1;
        }
        let previous = std::mem::replace(&mut self.snapshot.entries, entries);
        if let Some(id) = self.pending.take() {
            let response = methods::respond::<StateSnapshotMethod>(id, &self.snapshot)?;
            send(socket, &response).await?;
            self.subscribed = true;
        } else if changed {
            let mut changes = Entries::new();
            for (key, value) in &self.snapshot.entries {
                if previous.get(key) != Some(value) {
                    changes.insert(key.clone(), value.clone());
                }
            }
            for key in previous.keys() {
                if !self.snapshot.entries.contains_key(key) {
                    changes.insert(key.clone(), StateValue::Unknown);
                }
            }
            let delta = StateDelta {
                stream: self.snapshot.stream.clone(),
                seq: self.snapshot.seq,
                changes,
            };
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
    ) -> Result<()> {
        let invocation = action.invocation.clone();
        let ack = ActionAck {
            invocation: invocation.clone(),
        };
        send(socket, &methods::respond::<ActionInvokeMethod>(id, &ack)?).await?;
        lifecycle(socket, &invocation, ActionPhase::Accepted).await?;
        let Ok(permit) = self.workers.actions.clone().try_acquire_owned() else {
            let busy = ActionPhase::Failed {
                reason: "agent busy".into(),
            };
            return lifecycle(socket, &invocation, busy).await;
        };
        lifecycle(socket, &invocation, ActionPhase::Running).await?;
        let assets = self.workers.assets.clone();
        let permit = Arc::new(permit);
        if action.action.starts_with("obs.")
            && let Some(obs) = self.workers.obs.clone()
        {
            let reservation = self.workers.agent.reserve_invocation(&invocation);
            self.actions.spawn(async move {
                let phase = match reservation {
                    Ok(()) => obs.execute(action).await,
                    Err(error) => ActionPhase::Failed {
                        reason: error.to_string(),
                    },
                };
                (invocation, phase, permit)
            });
            return Ok(());
        }
        let prepared = self.workers.agent.prepare_action(action);
        self.actions.spawn(async move {
            let phase = match execute(prepared, assets, permit.clone()).await {
                Ok(()) => ActionPhase::Done,
                Err(error) => ActionPhase::Failed {
                    reason: error.to_string(),
                },
            };
            // The permit bounds both running work and unsent completions.
            (invocation, phase, permit)
        });
        Ok(())
    }
}

async fn execute(
    action: Result<PreparedAction, AgentError>,
    assets: Option<Arc<Assets>>,
    permit: Arc<OwnedSemaphorePermit>,
) -> Result<(), AgentError> {
    let action = action?;
    let sound = match action.asset() {
        Some(hash) => Some(
            assets
                .ok_or(AgentError::Unavailable)?
                .sound(hash)
                .await
                .map_err(|_| AgentError::Sound)?,
        ),
        None => None,
    };
    spawn_blocking(move || {
        // The socket may close while an OS call is still running.
        let _permit = permit;
        action.execute(sound)
    })
    .await
    .map_err(|_| AgentError::Failed)?
}

async fn lifecycle(
    socket: &mut Socket,
    invocation: &InvocationId,
    phase: ActionPhase,
) -> Result<()> {
    let event = ActionLifecycle {
        invocation: invocation.clone(),
        phase,
        at_ms: None,
    };
    send(
        socket,
        &methods::notification::<ActionLifecycleNotification>(&event)?,
    )
    .await
}
