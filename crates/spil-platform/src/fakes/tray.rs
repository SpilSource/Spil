use std::sync::{Arc, Mutex};

use super::locked;
use crate::{MenuCallback, PlatformError, Tray, TrayMenuItem, TrayStatus};

#[derive(Default)]
struct State {
    status: Option<TrayStatus>,
    menu: Vec<TrayMenuItem>,
    on_select: Option<MenuCallback>,
}

#[derive(Clone, Default)]
pub struct FakeTray {
    state: Arc<Mutex<State>>,
}

impl FakeTray {
    #[must_use]
    pub fn status(&self) -> Option<TrayStatus> {
        locked(&self.state).status
    }

    #[must_use]
    pub fn menu(&self) -> Vec<TrayMenuItem> {
        locked(&self.state).menu.clone()
    }

    /// Simulates the user choosing an item. Returns whether the id is in the current menu.
    pub fn select(&self, id: &str) -> bool {
        let callback = {
            let state = locked(&self.state);
            if !state.menu.iter().any(|item| item.id == id) {
                return false;
            }
            state.on_select.clone()
        };
        callback.is_some_and(|callback| {
            callback(id);
            true
        })
    }
}

impl std::fmt::Debug for FakeTray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = locked(&self.state);
        f.debug_struct("FakeTray")
            .field("status", &state.status)
            .field("menu", &state.menu)
            .finish()
    }
}

impl Tray for FakeTray {
    fn set_status(&self, status: TrayStatus) -> Result<(), PlatformError> {
        locked(&self.state).status = Some(status);
        Ok(())
    }

    fn set_menu(
        &self,
        items: Vec<TrayMenuItem>,
        on_select: MenuCallback,
    ) -> Result<(), PlatformError> {
        let mut state = locked(&self.state);
        state.menu = items;
        state.on_select = Some(on_select);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn records_status_and_menu() {
        let tray = FakeTray::default();
        assert_eq!(tray.status(), None);
        tray.set_status(TrayStatus::Degraded).unwrap();
        let items = vec![TrayMenuItem {
            id: "quit".into(),
            label: "Quit".into(),
        }];
        tray.set_menu(items.clone(), Arc::new(|_| {})).unwrap();
        assert_eq!(tray.status(), Some(TrayStatus::Degraded));
        assert_eq!(tray.menu(), items);
    }

    #[test]
    fn select_invokes_callback_with_known_ids_only() {
        let tray = FakeTray::default();
        let chosen = Arc::new(Mutex::new(Vec::new()));
        let callback = {
            let chosen = Arc::clone(&chosen);
            Arc::new(move |id: &str| chosen.lock().unwrap().push(id.to_owned()))
        };
        tray.set_menu(
            vec![TrayMenuItem {
                id: "quit".into(),
                label: "Quit".into(),
            }],
            callback,
        )
        .unwrap();
        assert!(tray.select("quit"));
        assert!(!tray.select("missing"));
        assert_eq!(*chosen.lock().unwrap(), vec!["quit".to_owned()]);
    }
}
