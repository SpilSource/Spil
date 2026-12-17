use std::path::Path;

use crate::PlatformError;

pub trait UpdateInstall: Send + Sync {
    /// Atomically swaps the running executable for the file at `new`.
    fn replace_running_binary(&self, new: &Path) -> Result<(), PlatformError>;
}
