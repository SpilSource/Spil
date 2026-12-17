use std::fmt::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use sha2::{Digest, Sha256};
use spil_platform::{Capability, Platform, TrayMenuItem};
use spil_protocol::ActionInvoke;

use super::{AgentError, store::Store};

pub(super) struct Policy {
    platform: Platform,
    shutdown: AtomicBool,
    state: Mutex<State>,
}

struct State {
    store: Option<Store>,
    generation: u64,
    pending: Option<String>,
    last_grant: Option<Instant>,
}

impl Policy {
    pub(super) fn install(
        platform: &Platform,
        data_dir: PathBuf,
        enabled: bool,
    ) -> Result<Arc<Self>, AgentError> {
        let store = enabled.then(|| Store::open(data_dir)).transpose()?;
        let policy = Arc::new(Self {
            platform: platform.clone(),
            shutdown: AtomicBool::new(false),
            state: Mutex::new(State {
                store,
                generation: 0,
                pending: None,
                last_grant: None,
            }),
        });
        if platform.capabilities().contains(Capability::Tray) {
            let mut state = policy.state.lock().map_err(|_| AgentError::Policy)?;
            if policy.menu(&mut state, None).is_err() && enabled {
                return Err(AgentError::Policy);
            }
        }
        Ok(policy)
    }

    pub(super) fn shutdown_requested(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }

    pub(super) fn authorize(
        self: &Arc<Self>,
        os: &str,
        action: &ActionInvoke,
        value: &str,
        received: Instant,
    ) -> Result<(), AgentError> {
        let bytes = serde_json::to_vec(&("spil-agent-v1", os, &action.action, &action.params))
            .map_err(|_| AgentError::Invalid)?;
        let mut digest = String::with_capacity(64);
        for byte in Sha256::digest(bytes) {
            write!(digest, "{byte:02x}").map_err(|_| AgentError::Policy)?;
        }
        let mut state = self.state.lock().map_err(|_| AgentError::Policy)?;
        if self.shutdown_requested() {
            return Err(AgentError::Unavailable);
        }
        // A grant can only enable a fresh press, not buffered work.
        if state.last_grant.is_some_and(|grant| received <= grant) {
            return Err(AgentError::ApprovalRequired);
        }
        if state
            .store
            .as_ref()
            .ok_or(AgentError::Policy)?
            .contains(&digest)
        {
            return Ok(());
        }

        // Never swap the item under a user's cursor or queue a later execution.
        if state.pending.is_none() {
            let review = format!("{}: {value}", action.action);
            state.pending = Some(digest);
            if self.menu(&mut state, Some(&review)).is_err() {
                state.pending = None;
                state.store = None;
                return Err(AgentError::Policy);
            }
            drop(state);
            let _ = self
                .platform
                .notify()
                .notify("Spil: review in tray", &review);
        }
        Err(AgentError::ApprovalRequired)
    }

    fn menu(self: &Arc<Self>, state: &mut State, review: Option<&str>) -> Result<(), AgentError> {
        state.generation += 1;
        let generation = state.generation;
        let mut items = Vec::new();
        if let Some(review) = review {
            items.push(item(format!("deny-{generation}"), "Deny request"));
            items.push(item(
                format!("approve-{generation}"),
                format!("Approve {review}"),
            ));
        }
        if state.store.is_some() {
            items.push(item("revoke", "Revoke all approvals"));
        }
        items.push(item("quit", "Quit Spil"));

        // The platform retains the callback. Bind both the callback and the ID to this review.
        let weak = Arc::downgrade(self);
        self.platform
            .tray()
            .set_menu(
                items,
                Arc::new(move |id| {
                    if let Some(policy) = weak.upgrade() {
                        policy.select(generation, id);
                    }
                }),
            )
            .map_err(|_| AgentError::Policy)
    }

    fn select(self: &Arc<Self>, generation: u64, id: &str) {
        if id == "quit" {
            self.shutdown.store(true, Ordering::Release);
            return;
        }
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.generation != generation || self.shutdown_requested() {
            return;
        }
        let result = if id == "revoke" {
            state.pending = None;
            let Some(store) = state.store.as_mut() else {
                return;
            };
            store.revoke().map(|()| "All approvals revoked")
        } else if id == format!("approve-{generation}") {
            let Some(digest) = state.pending.take() else {
                return;
            };
            let Some(store) = state.store.as_mut() else {
                return;
            };
            store.approve(digest).map(|()| {
                state.last_grant = Some(Instant::now());
                "Approved. Press again to run."
            })
        } else if id == format!("deny-{generation}") && state.pending.take().is_some() {
            Ok("Request denied")
        } else {
            return;
        };
        let message = if self.menu(&mut state, None).is_err() {
            state.store = None;
            "Tray unavailable. Shell and input disabled."
        } else {
            result.unwrap_or("Could not save decision. Check the local approvals file.")
        };
        drop(state);
        let _ = self.platform.notify().notify("Spil", message);
    }
}

fn item(id: impl Into<String>, label: impl Into<String>) -> TrayMenuItem {
    TrayMenuItem {
        id: id.into(),
        label: label.into(),
    }
}
