//! Agent-local OBS WebSocket v5 connector.

mod actions;
mod state;
#[cfg(test)]
mod tests;
mod wire;

pub use actions::actions;
pub use state::keys;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use futures_util::stream::{Peekable, Stream, StreamExt, poll_fn};
use spil_protocol::{ActionInvoke, ActionPhase, SecretString, StateValue};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, interval_at, sleep, timeout},
};
use wire::Session;

type Request = (ActionInvoke, oneshot::Sender<ActionPhase>);
type Publisher = watch::Sender<Option<Arc<BTreeMap<String, StateValue>>>>;

const DEADLINE: Duration = Duration::from_secs(5);
const REFRESH: Duration = Duration::from_secs(30);
const MIN_RETRY: Duration = Duration::from_millis(500);
const MAX_RETRY: Duration = Duration::from_secs(30);

// Neither OBS comments nor raw transport errors are safe to forward to surfaces.
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("OBS is offline")]
    Offline,
    #[error("OBS requires a password")]
    Password,
    #[error("OBS connection failed")]
    Connection,
    #[error("Invalid OBS WebSocket v5 response")]
    Protocol,
    #[error("OBS timed out")]
    Timeout(#[from] tokio::time::error::Elapsed),
    #[error("Invalid OBS action or parameters")]
    Invalid,
    #[error("OBS rejected {0} (code {1})")]
    Rejected(&'static str, u64),
}

impl Error {
    fn failed(&self) -> ActionPhase {
        ActionPhase::Failed {
            reason: self.to_string(),
        }
    }
}

/// Keep OBS connected until the caller closes the action queue. Only a complete
/// initial snapshot makes the session available to new invocations.
pub async fn run(
    address: std::net::SocketAddr,
    password: Option<SecretString>,
    mut requests: mpsc::Receiver<Request>,
    state: Publisher,
) {
    state.send_replace(None);
    if !address.ip().is_loopback() || address.port() == 0 {
        return;
    }
    let mut requests = poll_fn(|cx| requests.poll_recv(cx)).peekable();
    let mut backoff = MIN_RETRY;
    let mut delay = Duration::ZERO;
    loop {
        let password = password.as_ref();
        let connect = async move {
            sleep(delay).await;
            timeout(DEADLINE, Session::connect(address, password)).await?
        };
        tokio::pin!(connect);
        // Keep draining during backoff, TCP/WebSocket negotiation and hydration.
        // A button pressed while offline must never fire after a reconnect.
        let connected = loop {
            tokio::select! {
                biased;
                next = requests.next() => {
                    let Some((_, reply)) = next else { return };
                    let _ = reply.send(Error::Offline.failed());
                }
                result = &mut connect => break result,
            }
        };
        let error = match connected {
            Ok(mut session) => {
                backoff = MIN_RETRY;
                session.state.publish_to(state.clone());
                let result = serve(&mut session, &mut requests).await;
                state.send_replace(None);
                match result {
                    Ok(()) => return,
                    Err(error) => error,
                }
            }
            Err(error) => error,
        };
        tracing::debug!(%error, ?backoff, "OBS reconnect pending");
        delay = backoff;
        backoff = (backoff * 2).min(MAX_RETRY);
    }
}

async fn serve(
    session: &mut Session,
    requests: &mut Peekable<impl Stream<Item = Request> + Unpin>,
) -> Result<(), Error> {
    // Periodic reads also bound how long a silent, wedged OBS can appear live.
    let mut refresh = interval_at(Instant::now() + REFRESH, REFRESH);
    loop {
        if session.state.refresh {
            operation(requests, session.snapshot()).await?;
        }
        tokio::select! {
            event = session.event() => event?,
            _ = refresh.tick() => session.state.refresh = true,
            next = requests.next() => {
                let Some((action, reply)) = next else { return Ok(()) };
                if reply.is_closed() {
                    continue;
                }
                let result = operation(requests, actions::invoke(session, action)).await;
                let phase = result.as_ref().map_or_else(Error::failed, |_| ActionPhase::Done);
                let _ = reply.send(phase);
                match result {
                    Ok(()) | Err(Error::Invalid | Error::Rejected(..)) => (),
                    Err(error) => return Err(error),
                }
            }
        }
    }
}

async fn operation(
    requests: &mut Peekable<impl Stream<Item = Request> + Unpin>,
    work: impl Future<Output = Result<(), Error>>,
) -> Result<(), Error> {
    // Peek so shutdown interrupts a stuck RPC without consuming the next
    // invocation. On disconnect the offline loop will reject it instead.
    let work = timeout(DEADLINE, work);
    tokio::pin!(work);
    tokio::select! {
        result = &mut work => result?,
        next = std::pin::Pin::new(requests).peek() => match next {
            None => Err(Error::Offline),
            Some(_) => work.await?,
        },
    }
}
