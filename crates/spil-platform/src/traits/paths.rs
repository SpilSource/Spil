use std::path::PathBuf;

use crate::PlatformError;

/// Per-user directories for the app named `spil`.
pub trait Paths: Send + Sync {
    fn config_dir(&self) -> Result<PathBuf, PlatformError>;
    fn data_dir(&self) -> Result<PathBuf, PlatformError>;
    fn cache_dir(&self) -> Result<PathBuf, PlatformError>;
    fn log_dir(&self) -> Result<PathBuf, PlatformError>;
}
