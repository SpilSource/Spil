//! The CLI group admits peers; configured layouts may select ordered subsets.
//! Peers become eligible only after a complete snapshot.
mod bindings;
mod groups;
mod socket;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::json;
use spil_model::machine::MachineGroup;
use spil_protocol::{
    ActionInvoke, ActionPhase, ErrorObject, SecretString, StateDelta, StateSnapshot, StateValue,
};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot, watch};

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
    changes: watch::Sender<u64>,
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
    catalog: spil_protocol::Capabilities,
    entries: Option<Entries>,
    send: mpsc::Sender<ActionInvoke>,
}

#[derive(Debug)]
struct Registry {
    peers: HashMap<String, Peer>,
    availability: HashMap<String, groups::Availability>,
    changes: watch::Sender<u64>,
    selection: u64,
    snapshot: Arc<StateSnapshot>,
    events: broadcast::Sender<Arc<Event>>,
    pending: Option<Pending>,
}

struct Pending {
    machine: String,
    origin: Origin,
    action: ActionInvoke,
    phase: ActionPhase,
}

enum Origin {
    Deck(usize),
    Request(oneshot::Sender<ActionPhase>),
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending").finish_non_exhaustive()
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
        let changes = watch::Sender::new(0);
        let registry = Registry {
            peers: HashMap::new(),
            availability: group
                .members
                .iter()
                .map(|name| (name.clone(), Default::default()))
                .collect(),
            changes: changes.clone(),
            selection: 0,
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
            changes,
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
            let obs = obs_online(peer);
            StateValue::Known(json!(
                peer.actions
                    .iter()
                    .filter(|a| obs || !a.starts_with("obs."))
                    .collect::<Vec<_>>()
            ))
        }),
    );
    entries
}

fn obs_online(peer: &Peer) -> bool {
    matches!(peer.entries.as_ref().and_then(|e|e.get("obs.online")),Some(StateValue::Known(v)) if v==true)
}

impl Registry {
    fn refresh(&mut self, group: &MachineGroup) {
        self.refresh_groups();
        let (active, _) = self.select(group);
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
        if entries.get("machine") != self.snapshot.entries.get("machine") {
            self.selection = seq;
        }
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
        let Origin::Deck(index) = pending.origin else {
            return;
        };
        let _ = self.events.send(Arc::new(Event {
            action: Some((index, event(&pending.action, pending.phase.clone()))),
            delta: None,
            snapshot: self.snapshot.clone(),
        }));
    }
}

impl Pc {
    #[cfg(test)]
    pub(crate) async fn selected(&self) -> (Arc<StateSnapshot>, u64) {
        let registry = self.registry.lock().await;
        (registry.snapshot.clone(), registry.selection)
    }

    pub(crate) async fn catalogs(
        &self,
        config: &spil_model::config::Config,
    ) -> BTreeMap<String, spil_protocol::Capabilities> {
        let registry = self.registry.lock().await;
        std::iter::once(&self.group)
            .chain(
                config
                    .machines
                    .values()
                    .filter(|group| !matches!(group.id.as_str(), "pc" | "mock")),
            )
            .map(|group| {
                let catalog = registry
                    .select(group)
                    .0
                    .map(|(_, peer)| peer.catalog.clone())
                    .unwrap_or_default();
                (group.id.to_string(), catalog)
            })
            .collect()
    }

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
                origin: Origin::Deck(index),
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
        if let Some(peer) = registry.peers.get_mut(name)
            && peer.entries != entries
        {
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
                if let Origin::Request(reply) = finished.origin {
                    let _ = reply.send(finished.phase.clone());
                }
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

impl Pc {
    pub(crate) async fn cache_bytes(&self, machine: &str) -> Option<u64> {
        let registry = self.registry.lock().await;
        let StateValue::Known(value) = registry
            .peers
            .get(machine)?
            .entries
            .as_ref()?
            .get("cache_bytes")?
        else {
            return None;
        };
        value.as_u64()
    }

    pub(crate) async fn outputs(&self) -> (crate::api::audio::AudioBoard, u64) {
        let registry = self.registry.lock().await;
        let mut board = crate::api::audio::AudioBoard::default();
        let Some(name) = bindings::known(&registry.snapshot, "machine").and_then(|v| v.as_str())
        else {
            return (board, registry.selection);
        };
        board.machine = Some(name.to_owned());
        board.os = bindings::known(&registry.snapshot, "os")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        if let Some(peer) = registry.peers.get(name)
            && peer.actions.iter().any(|a| a == "audio.play")
            && let Some(entries) = &peer.entries
        {
            let ready = |k| matches!(entries.get(k), Some(StateValue::Known(v)) if v==true);
            board.monitor = ready("audio_monitor");
            board.mic = ready("audio_mic");
        }
        (board, registry.selection)
    }

    pub(crate) async fn invoke(
        &self,
        machine: &str,
        selection: u64,
        action: ActionInvoke,
    ) -> crate::security::HttpResult<ActionPhase> {
        self.invoke_on(&self.group, machine, selection, action)
            .await
    }

    // Reserve the action in the same critical section used by physical deck
    // presses. A failed send or disconnection is terminal, even during failover.
    async fn invoke_on(
        &self,
        group: &MachineGroup,
        machine: &str,
        selection: u64,
        action: ActionInvoke,
    ) -> crate::security::HttpResult<ActionPhase> {
        use axum::http::StatusCode;
        let (reply, receiver) = oneshot::channel();
        {
            let mut registry = self.registry.lock().await;
            let (snapshot, current) = registry.snapshot_for(group);
            if registry.pending.is_some() || current != selection {
                return Err(StatusCode::CONFLICT);
            }
            let peer = registry
                .peers
                .get(machine)
                .filter(|p| {
                    p.entries.is_some()
                        && p.actions.contains(&action.action)
                        && (!action.action.starts_with("obs.") || obs_online(p))
                        && bindings::known(&snapshot, "machine").is_some_and(|v| v == machine)
                })
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
            peer.send
                .try_send(action.clone())
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            registry.pending = Some(Pending {
                machine: machine.into(),
                origin: Origin::Request(reply),
                action,
                phase: ActionPhase::Accepted,
            });
        }
        receiver.await.map_err(|_| StatusCode::BAD_GATEWAY)
    }
}
