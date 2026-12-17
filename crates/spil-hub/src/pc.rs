//! One ordered machine group for the local PC deck. Peers become eligible
//! only after a complete snapshot, and never inherit another peer's work.
mod bindings;
mod socket;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::json;
use spil_model::machine::MachineGroup;
use spil_protocol::{
    ActionInvoke, ActionPhase, ErrorObject, SecretString, StateDelta, StateSnapshot, StateValue,
};
use tokio::sync::{Mutex, broadcast, mpsc};

use crate::AppState;
use crate::state::{Event, MAX_SEQUENCE, Subscription, event};

pub use bindings::PcBindings;
pub(crate) use socket::upgrade;

type Entries = BTreeMap<String, StateValue>;

#[derive(Debug, thiserror::Error)]
pub enum PcError {
    #[error("expected 1–32 unique machine IDs, each 1–64 lowercase letters, digits, - or _")]
    Members,
    #[error("SPIL_AGENT_TOKEN must contain 32–128 ASCII letters or digits")]
    Token,
    #[error("expected four optional PC shortcuts with label, supported action and params")]
    Bindings,
}

#[derive(Debug)]
pub(crate) struct Pc {
    token: Option<SecretString>,
    pub(crate) bindings: PcBindings,
    group: MachineGroup,
    registry: Mutex<Registry>,
}

impl Pc {
    pub(crate) fn members(&self) -> &[String] {
        &self.group.members
    }
}

#[derive(Debug)]
struct Peer {
    actions: Vec<String>,
    entries: Option<Entries>,
    send: mpsc::Sender<ActionInvoke>,
}

#[derive(Debug)]
struct Registry {
    peers: HashMap<String, Peer>,
    snapshot: Arc<StateSnapshot>,
    events: broadcast::Sender<Arc<Event>>,
    pending: Option<Pending>,
}

struct Pending {
    machine: String,
    index: usize,
    action: ActionInvoke,
    phase: ActionPhase,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl AppState {
    /// Opt in to a local PC group. The listener must be bound to loopback.
    pub fn with_pc(
        self,
        members: Vec<String>,
        token: SecretString,
        bindings: PcBindings,
    ) -> Result<Self, PcError> {
        if !(32..=128).contains(&token.expose().len())
            || !token.expose().bytes().all(|c| c.is_ascii_alphanumeric())
        {
            return Err(PcError::Token);
        }
        self.pc_group(members, Some(token), bindings)
    }

    pub fn with_paired_pc(
        self,
        members: Vec<String>,
        bindings: PcBindings,
    ) -> Result<Self, PcError> {
        self.pc_group(members, None, bindings)
    }

    fn pc_group(
        mut self,
        members: Vec<String>,
        token: Option<SecretString>,
        bindings: PcBindings,
    ) -> Result<Self, PcError> {
        if !(1..=32).contains(&members.len())
            || members.iter().collect::<HashSet<_>>().len() != members.len()
            || members.iter().any(|name| {
                !(1..=64).contains(&name.len())
                    || !name.bytes().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_')
                    })
            })
        {
            return Err(PcError::Members);
        }
        let group = MachineGroup {
            id: "pc".parse().map_err(|_| PcError::Members)?,
            notes: None,
            members,
        };
        let registry = Registry {
            peers: HashMap::new(),
            snapshot: Arc::new(StateSnapshot {
                stream: "pc".into(),
                seq: 0,
                entries: project(None),
            }),
            events: broadcast::Sender::new(256),
            pending: None,
        };
        self.pc = Some(Arc::new(Pc {
            group,
            token,
            bindings,
            registry: Mutex::new(registry),
        }));
        Ok(self)
    }
}

fn project(active: Option<(&str, &Peer)>) -> Entries {
    let mut entries = Entries::new();
    for key in ["volume", "muted", "focused_app", "os"] {
        let value = active
            .and_then(|(_, peer)| peer.entries.as_ref()?.get(key))
            .cloned()
            .unwrap_or(StateValue::Unknown);
        entries.insert(key.to_owned(), value);
    }
    entries.insert(
        "machine".into(),
        active.map_or(StateValue::Unknown, |(name, _)| {
            StateValue::Known(json!(name))
        }),
    );
    entries.insert(
        "actions".into(),
        active.map_or(StateValue::Unknown, |(_, peer)| {
            StateValue::Known(json!(peer.actions))
        }),
    );
    entries
}

impl Registry {
    fn refresh(&mut self, group: &MachineGroup) {
        let active = group.members.iter().find_map(|name| {
            let peer = self.peers.get(name)?;
            peer.entries.as_ref()?;
            Some((name.as_str(), peer))
        });
        let entries = project(active);
        if entries == self.snapshot.entries || self.snapshot.seq >= MAX_SEQUENCE {
            return;
        }
        let changes = entries
            .iter()
            .filter(|(k, v)| self.snapshot.entries.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let seq = self.snapshot.seq + 1;
        self.snapshot = Arc::new(StateSnapshot {
            stream: "pc".into(),
            seq,
            entries,
        });
        let _ = self.events.send(Arc::new(Event {
            action: None,
            delta: Some(StateDelta {
                stream: "pc".into(),
                seq,
                changes,
            }),
            snapshot: self.snapshot.clone(),
        }));
    }

    fn publish(&self, pending: &Pending) {
        let _ = self.events.send(Arc::new(Event {
            action: Some((pending.index, event(&pending.action, pending.phase.clone()))),
            delta: None,
            snapshot: self.snapshot.clone(),
        }));
    }
}

impl Pc {
    pub(crate) async fn subscribe(&self) -> Subscription {
        let registry = self.registry.lock().await;
        Subscription {
            snapshot: registry.snapshot.clone(),
            events: registry.events.subscribe(),
        }
    }

    pub(crate) async fn press(
        &self,
        index: usize,
        seen: &StateSnapshot,
    ) -> Result<(), ErrorObject> {
        let mut registry = self.registry.lock().await;
        // Never translate a stale tap into a command on a different computer.
        if registry.pending.is_some()
            || registry.snapshot.seq != seen.seq
            || seen.seq >= MAX_SEQUENCE
        {
            return Ok(());
        }
        let Some(name) = bindings::known(seen, "machine").and_then(|v| v.as_str()) else {
            return Ok(());
        };
        let Some(peer) = registry.peers.get(name) else {
            return Ok(());
        };
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes)
            .map_err(|_| ErrorObject::internal("cannot generate invocation ID"))?;
        let id = u128::from_le_bytes(bytes);
        let Some(action) = self
            .bindings
            .action(index, seen, format!("pc-{id:032x}").into())
        else {
            return Ok(());
        };
        if peer.send.try_send(action.clone()).is_ok() {
            let pending = Pending {
                machine: name.to_owned(),
                index,
                action,
                phase: ActionPhase::Accepted,
            };
            registry.publish(&pending);
            registry.pending = Some(pending);
        }
        Ok(())
    }

    async fn update(&self, name: &str, entries: Option<Entries>) {
        let mut registry = self.registry.lock().await;
        if let Some(peer) = registry.peers.get_mut(name) {
            peer.entries = entries;
            registry.refresh(&self.group);
        }
    }

    async fn transition(&self, name: &str, phase: ActionPhase, hub: &AppState) {
        let mut registry = self.registry.lock().await;
        let Some(pending) = registry.pending.as_mut() else {
            return;
        };
        if pending.machine != name || !pending.phase.can_transition_to(&phase) {
            return;
        }
        pending.phase = phase;
        if pending.phase.is_terminal() {
            if let Some(finished) = registry.pending.take() {
                registry.publish(&finished);
                drop(registry);
                let terminal = event(&finished.action, finished.phase);
                // The OS operation already happened. A journal error cannot undo it.
                if let Err(error) = hub.store.record(&finished.action, &terminal, None).await {
                    tracing::error!(%error, "could not record PC action");
                }
            }
        } else if let Some(pending) = &registry.pending {
            registry.publish(pending);
        }
    }
}
