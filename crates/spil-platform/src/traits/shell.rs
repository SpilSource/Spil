use std::process::Command;

use crate::PlatformError;

pub trait Shell: Send + Sync {
    /// Builds an OS-appropriate shell invocation of `script`; the caller spawns it.
    fn command(&self, script: &str) -> Result<Command, PlatformError>;
}
