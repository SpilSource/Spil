//! Synchronous agent policy and dispatch. Keep one agent across hub connections.

mod actions;
mod cache;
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
use spil_protocol::{ActionInvoke, AssetHash, Capabilities, StateValue};

pub use cache::{MAX_SOUND_BYTES, SoundCache, VerifiedSound};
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
    #[error("sound unavailable or invalid")]
    Sound,
    #[error("shell command timed out")]
    Timeout,
}

#[derive(Clone)]
pub struct Agent(Arc<Runtime>);

/// One reserved invocation. Only a validated playback can initiate a download.
pub struct PreparedAction {
    agent: Agent,
    work: Work,
}

enum Work {
    Play(actions::Playback),
    Local(ActionInvoke, Instant),
}

impl std::fmt::Debug for PreparedAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedAction").finish_non_exhaustive()
    }
}

impl PreparedAction {
    pub fn asset(&self) -> Option<AssetHash> {
        match &self.work {
            Work::Play(play) => Some(play.hash),
            Work::Local(..) => None,
        }
    }

    pub fn execute(self, sound: Option<VerifiedSound>) -> Result<(), AgentError> {
        if self.agent.shutdown_requested() {
            return Err(AgentError::Unavailable);
        }
        let runtime = &self.agent.0;
        match self.work {
            Work::Local(action, received) => actions::dispatch(runtime, &action, received),
            Work::Play(play) => {
                let sound = sound
                    .filter(|s| s.hash == play.hash)
                    .ok_or(AgentError::Sound)?;
                runtime
                    .platform
                    .audio_out()
                    .play_sound(&sound.bytes, play.monitor, play.mic, play.duck)
                    .map_err(|_| AgentError::Failed)
            }
        }
    }
}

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
        self.entries_with_cache(0)
    }

    pub fn entries_with_cache(&self, cache_bytes: usize) -> BTreeMap<String, StateValue> {
        state::entries(&self.0.platform, &self.0.os, cache_bytes)
    }

    pub fn execute(&self, action: &ActionInvoke) -> Result<(), AgentError> {
        self.prepare_action(action.clone())?.execute(None)
    }

    /// Capture receipt before the network acknowledgement or any worker queue.
    pub fn prepare(
        &self,
        action: ActionInvoke,
    ) -> impl FnOnce() -> Result<(), AgentError> + Send + 'static {
        let prepared = self.prepare_action(action);
        move || prepared?.execute(None)
    }

    /// Share the invocation namespace between agent-core and agent-local connectors.
    pub fn reserve_invocation(
        &self,
        invocation: &spil_protocol::InvocationId,
    ) -> Result<(), AgentError> {
        let id = invocation.as_str();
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
        if self.shutdown_requested() {
            return Err(AgentError::Unavailable);
        }
        Ok(())
    }

    pub fn prepare_action(&self, action: ActionInvoke) -> Result<PreparedAction, AgentError> {
        let received = Instant::now();
        self.reserve_invocation(&action.invocation)?;
        if !self
            .0
            .capabilities
            .actions
            .iter()
            .any(|a| a.id == action.action)
        {
            return Err(AgentError::Unavailable);
        }
        let work = if action.action == "audio.play" {
            Work::Play(actions::playback(&action.params)?)
        } else {
            Work::Local(action, received)
        };
        Ok(PreparedAction {
            agent: self.clone(),
            work,
        })
    }

    pub fn set_status(&self, status: TrayStatus) {
        let _ = self.0.platform.tray().set_status(status);
    }

    pub fn update_available(&self, version: &str) {
        let message = format!("Spil {version} is available. Review it in hub administration.");
        if self
            .0
            .platform
            .notify()
            .notify("Spil update", &message)
            .is_err()
        {
            eprintln!("{message}");
        }
    }

    pub fn shutdown_requested(&self) -> bool {
        self.0.policy.shutdown_requested()
    }
}
