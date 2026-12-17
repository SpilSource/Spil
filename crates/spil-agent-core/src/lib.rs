//! Synchronous agent policy and dispatch. Keep one agent across hub connections.

mod actions;
mod policy;
mod shell;
mod state;
mod store;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use sha2::{Digest, Sha256};
use spil_platform::{Capability, Platform, TrayStatus};
use spil_protocol::{ActionInvoke, Capabilities, StateValue};

use policy::Policy;

/// Safe to report to the hub. Backend errors, scripts and input can contain credentials.
#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("action unavailable")]
    Unavailable,
    #[error("invalid action parameters")]
    Invalid,
    #[error("invocation already received")]
    Duplicate,
    #[error("agent invocation limit reached; restart required")]
    Limit,
    #[error("local approval required in the Spil tray; press again after approval")]
    ApprovalRequired,
    #[error("local approval policy unavailable")]
    Policy,
    #[error("platform action failed")]
    Failed,
    #[error("shell command timed out")]
    Timeout,
}

#[derive(Clone)]
pub struct Agent(Arc<Runtime>);

struct Runtime {
    platform: Platform,
    os: String,
    capabilities: Capabilities,
    policy: Arc<Policy>,
    namespace: [u8; 32],
}

impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agent")
            .field("os", &self.0.os)
            .field("platform", &self.0.platform)
            .finish_non_exhaustive()
    }
}

impl Agent {
    pub fn new(
        platform: Platform,
        os: &str,
        data_dir: PathBuf,
        allow_shell: bool,
        allow_input: bool,
    ) -> Result<Self, AgentError> {
        let available = platform.capabilities();
        let tray = available.contains(Capability::Tray);
        let shell = allow_shell && tray && available.contains(Capability::Shell);
        let input = allow_input && tray && available.contains(Capability::Input);
        let namespace = Sha256::digest(data_dir.as_os_str().as_encoded_bytes()).into();
        let policy = Policy::install(&platform, data_dir, shell || input)?;
        let capabilities = Capabilities {
            actions: actions::declarations(&platform, shell, input),
            state: state::declarations(),
            ..Capabilities::default()
        };
        Ok(Self(Arc::new(Runtime {
            platform,
            os: os.into(),
            capabilities,
            policy,
            namespace,
        })))
    }

    pub fn capabilities(&self) -> Capabilities {
        self.0.capabilities.clone()
    }

    pub fn entries(&self) -> BTreeMap<String, StateValue> {
        state::entries(&self.0.platform, &self.0.os)
    }

    pub fn execute(&self, action: &ActionInvoke) -> Result<(), AgentError> {
        self.execute_received(action, Instant::now())
    }

    /// Capture receipt before the network acknowledgement or any worker queue.
    pub fn prepare(
        &self,
        action: ActionInvoke,
    ) -> impl FnOnce() -> Result<(), AgentError> + Send + 'static {
        let received = Instant::now();
        let agent = self.clone();
        move || agent.execute_received(&action, received)
    }

    fn execute_received(&self, action: &ActionInvoke, started: Instant) -> Result<(), AgentError> {
        let id = action.invocation.as_str();
        if id.is_empty() || id.len() > 256 {
            return Err(AgentError::Invalid);
        }
        {
            // Reserve even rejected attempts. Evicting old IDs would allow replay after approval.
            static SEEN: LazyLock<Mutex<HashSet<[u8; 32]>>> = LazyLock::new(Mutex::default);
            let key = Sha256::new()
                .chain_update(self.0.namespace)
                .chain_update(id.as_bytes())
                .finalize();
            let mut seen = SEEN.lock().map_err(|_| AgentError::Policy)?;
            if seen.len() >= 1_000_000 {
                return Err(AgentError::Limit);
            }
            if !seen.insert(key.into()) {
                return Err(AgentError::Duplicate);
            }
        }
        if self.shutdown_requested()
            || !self
                .0
                .capabilities
                .actions
                .iter()
                .any(|a| a.id == action.action)
        {
            return Err(AgentError::Unavailable);
        }
        actions::dispatch(&self.0, action, started)
    }

    pub fn set_status(&self, status: TrayStatus) {
        let _ = self.0.platform.tray().set_status(status);
    }

    pub fn shutdown_requested(&self) -> bool {
        self.0.policy.shutdown_requested()
    }
}
