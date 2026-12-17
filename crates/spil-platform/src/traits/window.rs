use std::sync::Arc;

use super::Subscription;
use crate::PlatformError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub process_name: String,
    pub title: String,
}

/// Receives the new focused window, or `None` when nothing is focused.
pub type FocusCallback = Arc<dyn Fn(Option<WindowInfo>) + Send + Sync>;

pub trait FocusedWindow: Send + Sync {
    fn current(&self) -> Result<Option<WindowInfo>, PlatformError>;
    /// Invokes `on_change` on every focus change until the returned handle is dropped.
    fn watch(&self, on_change: FocusCallback) -> Result<Subscription, PlatformError>;
}
