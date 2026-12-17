use std::sync::Arc;

use crate::PlatformError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayStatus {
    Connected,
    Degraded,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuItem {
    pub id: String,
    pub label: String,
}

/// Receives the `id` of the chosen menu item.
pub type MenuCallback = Arc<dyn Fn(&str) + Send + Sync>;

pub trait Tray: Send + Sync {
    fn set_status(&self, status: TrayStatus) -> Result<(), PlatformError>;
    /// Replaces the menu; `on_select` replaces any previously registered callback.
    fn set_menu(
        &self,
        items: Vec<TrayMenuItem>,
        on_select: MenuCallback,
    ) -> Result<(), PlatformError>;
}
