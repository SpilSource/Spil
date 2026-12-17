use std::sync::{Arc, Mutex};

use super::locked;
use crate::{FocusCallback, FocusedWindow, PlatformError, Subscription, WindowInfo};

#[derive(Default)]
struct State {
    current: Option<WindowInfo>,
    watchers: Vec<(u64, FocusCallback)>,
    next_id: u64,
}

#[derive(Clone, Default)]
pub struct FakeFocusedWindow {
    state: Arc<Mutex<State>>,
}

impl FakeFocusedWindow {
    /// Changes the focused window and notifies every active watcher.
    pub fn focus(&self, window: Option<WindowInfo>) {
        let watchers: Vec<FocusCallback> = {
            let mut state = locked(&self.state);
            state.current.clone_from(&window);
            state
                .watchers
                .iter()
                .map(|(_, callback)| Arc::clone(callback))
                .collect()
        };
        for callback in watchers {
            callback(window.clone());
        }
    }
}

impl std::fmt::Debug for FakeFocusedWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeFocusedWindow")
            .field("current", &locked(&self.state).current)
            .finish()
    }
}

impl FocusedWindow for FakeFocusedWindow {
    fn current(&self) -> Result<Option<WindowInfo>, PlatformError> {
        Ok(locked(&self.state).current.clone())
    }

    fn watch(&self, on_change: FocusCallback) -> Result<Subscription, PlatformError> {
        let id = {
            let mut state = locked(&self.state);
            let id = state.next_id;
            state.next_id += 1;
            state.watchers.push((id, on_change));
            id
        };
        let state = Arc::clone(&self.state);
        Ok(Subscription::new(move || {
            locked(&state)
                .watchers
                .retain(|(watcher, _)| *watcher != id);
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn window(name: &str) -> WindowInfo {
        WindowInfo {
            process_name: name.into(),
            title: format!("{name} window"),
        }
    }

    #[test]
    fn current_reflects_last_focus() {
        let fake = FakeFocusedWindow::default();
        assert_eq!(fake.current().unwrap(), None);
        fake.focus(Some(window("firefox")));
        assert_eq!(fake.current().unwrap(), Some(window("firefox")));
    }

    #[test]
    fn watchers_fire_until_subscription_dropped() {
        let fake = FakeFocusedWindow::default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sub = {
            let seen = Arc::clone(&seen);
            fake.watch(Arc::new(move |w| seen.lock().unwrap().push(w)))
                .unwrap()
        };
        fake.focus(Some(window("a")));
        fake.focus(None);
        drop(sub);
        fake.focus(Some(window("b")));
        assert_eq!(*seen.lock().unwrap(), vec![Some(window("a")), None]);
    }
}
