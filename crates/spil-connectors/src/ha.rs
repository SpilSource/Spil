//! Hub-side Home Assistant WebSocket connector.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use futures_util::SinkExt;
use spil_protocol::{ActionInvoke, ActionPhase, SecretString, StateValue};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_tungstenite::tungstenite::Message;
use tracing::instrument::WithSubscriber;

mod catalog;
mod service;
mod wire;

pub use service::actions;
use wire::{Incoming, Socket};

const STARTUP: Duration = Duration::from_secs(20);
const HEARTBEAT: Duration = Duration::from_secs(20);
const CALL_TIMEOUT: Duration = Duration::from_secs(15);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
const MAX_PENDING: usize = 32;

type Request = (ActionInvoke, oneshot::Sender<ActionPhase>);
type Catalog = BTreeMap<String, StateValue>;
type State = watch::Sender<Option<Arc<Catalog>>>;
type Pending = BTreeMap<u64, (Instant, oneshot::Sender<ActionPhase>)>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("invalid Home Assistant endpoint or credential")]
    Endpoint,
    #[error("Home Assistant transport failure")]
    Transport,
    #[error("unexpected Home Assistant response")]
    Protocol,
    #[error("Home Assistant catalog limit exceeded")]
    Limit,
    #[error("Home Assistant timed out")]
    Timeout,
}

/// Publish connector-relative entity keys, or `None` until fully synchronized.
/// The URL and token must come from trusted hub settings. Closing the request
/// channel stops the task; an interrupted service call is never retried.
pub async fn run(
    url: String,
    token: SecretString,
    mut requests: mpsc::Receiver<Request>,
    state: watch::Sender<Option<Arc<Catalog>>>,
) {
    // Tungstenite traces complete frames. Suppress the hub's tracing/log
    // bridge while polling this transport, including the auth exchange.
    drive(&url, &token, &mut requests, &state)
        .with_subscriber(tracing::Dispatch::none())
        .await;
}

fn failed(reason: &str) -> ActionPhase {
    ActionPhase::Failed {
        reason: reason.into(),
    }
}

async fn drive(
    url: &str,
    token: &SecretString,
    requests: &mut mpsc::Receiver<Request>,
    state: &State,
) {
    state.send_if_modified(|slot| slot.take().is_some());
    let mut delay = Duration::ZERO;
    loop {
        let startup = async move {
            sleep(delay).await;
            timeout(STARTUP, wire::connect(url, token)).await
        };
        tokio::pin!(startup);
        // Keep consuming and rejecting requests even during DNS, auth,
        // snapshot synchronization and backoff. Never drain them into a new session.
        let connected = loop {
            tokio::select! {
                biased;
                request = requests.recv() => {
                    let Some((_, reply)) = request else { return };
                    let _ = reply.send(failed("Home Assistant offline"));
                }
                result = &mut startup => break result,
            }
        };
        let mut next = (delay * 2).clamp(Duration::from_secs(1), MAX_BACKOFF);
        if let Ok(Ok((mut ws, catalog))) = connected {
            // Parsing the final snapshot can occupy a whole poll. Reject any
            // requests queued on other workers during that poll as well.
            for _ in 0..requests.len() {
                if let Ok((_, reply)) = requests.try_recv() {
                    let _ = reply.send(failed("Home Assistant offline"));
                }
            }
            if requests.is_closed() {
                return;
            }
            let started = Instant::now();
            state.send_replace(Some(Arc::new(catalog)));
            let mut pending = Pending::new();
            let stopped = online(&mut ws, requests, state, &mut pending).await.is_ok();
            state.send_replace(None);
            for (_, reply) in pending.into_values() {
                let _ = reply.send(failed("Home Assistant disconnected; outcome unknown"));
            }
            if stopped {
                return;
            }
            if started.elapsed() >= MAX_BACKOFF {
                next = Duration::from_secs(1);
            }
        }
        delay = next;
    }
}

async fn send(ws: &mut Socket, message: Message) -> Result<(), Error> {
    timeout(WRITE_TIMEOUT, ws.send(message))
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Transport)
}

async fn online(
    ws: &mut Socket,
    requests: &mut mpsc::Receiver<Request>,
    state: &State,
    pending: &mut Pending,
) -> Result<(), Error> {
    let mut id = wire::FIRST_CALL;
    let mut heartbeat = Instant::now() + HEARTBEAT;
    let mut awaiting_pong = false;
    loop {
        // Command IDs and deadlines both increase in dispatch order.
        let deadline = pending.values().next().map_or(heartbeat, |(time, _)| *time);
        tokio::select! {
            request = requests.recv() => {
                let Some((action, reply)) = request else { return Ok(()) };
                if reply.is_closed() {
                    continue;
                }
                if requests.is_closed() || pending.len() >= MAX_PENDING {
                    let _ = reply.send(failed("Home Assistant busy or stopping"));
                    continue;
                }
                let Some(command) = service::command(id, action) else {
                    let _ = reply.send(failed("Invalid Home Assistant service call"));
                    continue;
                };
                pending.insert(id, (Instant::now() + CALL_TIMEOUT, reply));
                id += 1;
                send(ws, command).await?;
            }
            frame = wire::receive(ws) => match frame? {
                Incoming::Change(change) => change.publish(state)?,
                Incoming::Pong => awaiting_pong = false,
                Incoming::Result(id, ok) => {
                    if let Some((_, reply)) = pending.remove(&id) {
                        let _ = reply.send(if ok { ActionPhase::Done } else {
                            failed("Home Assistant rejected the service call")
                        });
                    }
                }
                _ => return Err(Error::Protocol),
            },
            _ = sleep_until(deadline), if !pending.is_empty() => {
                if let Some((_, (_, reply))) = pending.pop_first() {
                    let _ = reply.send(failed("Home Assistant timed out; outcome unknown"));
                }
            }
            _ = sleep_until(heartbeat) => {
                if awaiting_pong {
                    return Err(Error::Timeout);
                }
                send(ws, Message::Ping(Default::default())).await?;
                awaiting_pong = true;
                heartbeat = Instant::now() + HEARTBEAT;
            }
        }
    }
}

#[cfg(test)]
mod tests;
