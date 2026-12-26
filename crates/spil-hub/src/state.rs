use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use spil_protocol::{ActionInvoke, ActionLifecycle, ActionPhase, StateDelta, StateSnapshot};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::deck::{Deck, DeckError};
use crate::pc::Pc;
use crate::store::{Store, StoreError};

pub(crate) const MAX_SEQUENCE: u64 = (1 << 53) - 1;

#[derive(Debug, thiserror::Error)]
pub enum HubError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Deck(#[from] DeckError),
    #[error("could not generate session identity: {0}")]
    Random(#[from] getrandom::Error),
    #[error("incompatible persisted state stream or sequence")]
    InvalidSnapshot,
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub(crate) hub_id: Arc<str>,
    pub(crate) deck: Arc<Deck>,
    pub(crate) pc: Option<Arc<Pc>>,
    pub(crate) security: Option<Arc<crate::HubSecurity>>,
    pub(crate) audio: Option<Arc<crate::audio::Audio>>,
    pub(crate) config: Option<Arc<crate::config::Editor>>,
    pub(crate) store: Arc<Store>,
    commands: mpsc::Sender<Command>,
}

pub(crate) struct Subscription {
    pub(crate) snapshot: Arc<StateSnapshot>,
    pub(crate) events: broadcast::Receiver<Arc<Event>>,
}

pub(crate) struct Event {
    pub(crate) action: Option<(usize, ActionLifecycle)>,
    pub(crate) delta: Option<StateDelta>,
    pub(crate) snapshot: Arc<StateSnapshot>,
}

enum Command {
    Subscribe(oneshot::Sender<Subscription>),
    Press(usize),
    Test(usize, oneshot::Sender<bool>),
}

impl AppState {
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, HubError> {
        let deck = Arc::new(Deck::new()?);
        let store = Arc::new(Store::open(path.as_ref()).await?);
        let initial = deck.initial();
        let snapshot = match store.load().await? {
            Some(saved) if saved.stream != initial.stream || saved.seq > MAX_SEQUENCE => {
                return Err(HubError::InvalidSnapshot);
            }
            Some(saved) => saved,
            None => initial,
        };
        let (commands, inbox) = mpsc::channel(64);
        let state = Self {
            deck: Arc::clone(&deck),
            hub_id: store.hub_id().into(),
            pc: None,
            security: None,
            audio: None,
            config: None,
            store: store.clone(),
            commands,
        };
        let runtime = Runtime {
            deck,
            store,
            snapshot: Arc::new(snapshot),
            events: broadcast::Sender::new(256),
            epoch: getrandom::u64()?,
            counter: 0,
        };
        tokio::spawn(runtime.run(inbox));
        Ok(state)
    }

    pub(crate) async fn subscribe(&self) -> Option<Subscription> {
        let (reply, result) = oneshot::channel();
        self.commands.send(Command::Subscribe(reply)).await.ok()?;
        result.await.ok()
    }

    pub(crate) async fn press(&self, index: usize) -> bool {
        self.commands.send(Command::Press(index)).await.is_ok()
    }

    pub(crate) async fn toggle(&self, index: usize) -> bool {
        let (reply, result) = oneshot::channel();
        self.commands
            .send(Command::Test(index, reply))
            .await
            .is_ok()
            && result.await.unwrap_or(false)
    }
}

// A single writer orders concurrent presses and creates each snapshot and delta
// subscription at the same point in that order. No socket I/O runs on this task.
struct Runtime {
    deck: Arc<Deck>,
    store: Arc<Store>,
    snapshot: Arc<StateSnapshot>,
    events: broadcast::Sender<Arc<Event>>,
    epoch: u64,
    counter: u64,
}

impl Runtime {
    async fn run(mut self, mut inbox: mpsc::Receiver<Command>) {
        while let Some(command) = inbox.recv().await {
            match command {
                Command::Subscribe(reply) => {
                    let _ = reply.send(Subscription {
                        snapshot: Arc::clone(&self.snapshot),
                        events: self.events.subscribe(),
                    });
                }
                Command::Press(index) => {
                    self.invoke(index).await;
                }
                Command::Test(index, reply) => {
                    let _ = reply.send(self.invoke(index).await);
                }
            }
        }
    }

    fn publish(&self, index: usize, lifecycle: ActionLifecycle, delta: Option<StateDelta>) {
        let _ = self.events.send(Arc::new(Event {
            action: Some((index, lifecycle)),
            delta,
            snapshot: Arc::clone(&self.snapshot),
        }));
    }

    async fn invoke(&mut self, index: usize) -> bool {
        self.counter += 1;
        let id = format!("{:016x}-{}", self.epoch, self.counter);
        let Some(action) = self.deck.action(index, id.into()) else {
            return false;
        };
        self.publish(index, event(&action, ActionPhase::Accepted), None);
        self.publish(index, event(&action, ActionPhase::Running), None);

        let mut candidate = Arc::clone(&self.snapshot);
        let change = self.deck.invoke(&action, &self.snapshot);
        let (phase, delta) = match change {
            Ok(changes) if candidate.seq < MAX_SEQUENCE => {
                let next = Arc::make_mut(&mut candidate);
                next.seq += 1;
                next.entries.extend(changes.clone());
                let delta = StateDelta {
                    stream: next.stream.clone(),
                    seq: next.seq,
                    changes,
                };
                (ActionPhase::Done, Some(delta))
            }
            Ok(_) => (
                ActionPhase::Failed {
                    reason: "state sequence exhausted".into(),
                },
                None,
            ),
            Err(error) => (
                ActionPhase::Failed {
                    reason: error.to_string(),
                },
                None,
            ),
        };
        let done = phase == ActionPhase::Done;
        let terminal = event(&action, phase);
        // A failed commit must never appear as a successful toggle on any surface.
        if let Err(error) = self.store.save(&action, &terminal, &candidate).await {
            tracing::error!(%error, invocation = %action.invocation, "action commit failed");
            let failed = ActionPhase::Failed {
                reason: "could not save action".into(),
            };
            self.publish(index, event(&action, failed), None);
            return false;
        }
        self.snapshot = candidate;
        self.publish(index, terminal, delta);
        done
    }
}

pub(crate) fn event(action: &ActionInvoke, phase: ActionPhase) -> ActionLifecycle {
    ActionLifecycle {
        invocation: action.invocation.clone(),
        phase,
        at_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|duration| duration.as_millis().try_into().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spil_protocol::StateValue;

    fn lifecycle(event: &Event) -> &ActionLifecycle {
        &event.action.as_ref().unwrap().1
    }

    #[tokio::test]
    async fn concurrent_toggles_are_ordered_and_durable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let hub = AppState::open(&path).await.unwrap();
        let mut observer = hub.subscribe().await.unwrap();
        let (first, second) = tokio::join!(hub.press(0), hub.press(0));
        assert!(first && second);
        let current = hub.subscribe().await.unwrap();
        assert_eq!(current.snapshot.seq, 2);
        assert_eq!(current.snapshot.entries, observer.snapshot.entries);
        let mut ids = Vec::new();
        for seq in 1..=2 {
            let accepted = observer.events.try_recv().unwrap();
            let running = observer.events.try_recv().unwrap();
            let done = observer.events.try_recv().unwrap();
            assert_eq!(lifecycle(&accepted).phase, ActionPhase::Accepted);
            assert_eq!(lifecycle(&running).phase, ActionPhase::Running);
            assert_eq!(lifecycle(&done).phase, ActionPhase::Done);
            assert_eq!(
                lifecycle(&accepted).invocation,
                lifecycle(&running).invocation
            );
            assert_eq!(lifecycle(&running).invocation, lifecycle(&done).invocation);
            ids.push(lifecycle(&done).invocation.clone());
            assert_eq!(done.delta.as_ref().unwrap().seq, seq);
            assert_eq!(
                done.snapshot.entries["mic"],
                StateValue::Known((seq == 1).into())
            );
        }
        assert_ne!(ids[0], ids[1]);
        let id = hub.hub_id.clone();
        drop(hub);
        let restored = AppState::open(&path).await.unwrap();
        assert_eq!(id, restored.hub_id);
        assert_eq!(
            restored.subscribe().await.unwrap().snapshot,
            current.snapshot
        );
    }

    #[tokio::test]
    async fn commit_failure_broadcasts_failure_without_publishing_a_delta() {
        use sqlx::Connection;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let hub = AppState::open(&path).await.unwrap();
        let mut observer = hub.subscribe().await.unwrap();
        let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
        let mut db = sqlx::SqliteConnection::connect_with(&options)
            .await
            .unwrap();
        sqlx::query("DROP TABLE action_history")
            .execute(&mut db)
            .await
            .unwrap();
        assert!(hub.press(0).await);
        let after = hub.subscribe().await.unwrap();
        assert_eq!(after.snapshot, observer.snapshot);
        let events = (0..3)
            .map(|_| observer.events.try_recv().unwrap())
            .collect::<Vec<_>>();
        assert!(events.iter().all(|e| e.delta.is_none()));
        assert_eq!(lifecycle(&events[0]).phase, ActionPhase::Accepted);
        assert_eq!(lifecycle(&events[1]).phase, ActionPhase::Running);
        assert!(matches!(
            lifecycle(&events[2]).phase,
            ActionPhase::Failed { .. }
        ));
    }
}
