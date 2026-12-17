mod model;
mod native;

use std::sync::{Arc, Mutex};

use spil_platform::{
    MenuCallback, Notify, Platform, PlatformError, Tray, TrayMenuItem, TrayStatus,
};

use model::Menus;
use native::Session;

pub(crate) fn install(platform: Platform) -> Platform {
    let tray = Arc::new(WindowsTray::default());
    platform.with_tray(tray.clone()).with_notify(tray)
}

#[derive(Default)]
struct WindowsTray {
    session: Mutex<Option<Arc<Session>>>,
    menus: Arc<Menus>,
}

impl WindowsTray {
    fn session(&self) -> Result<Arc<Session>, PlatformError> {
        let mut slot = self.session.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = slot.as_ref() {
            return Ok(session.clone());
        }
        // Explorer may not be ready yet at login. Leave failures retryable.
        let session = Arc::new(Session::start(self.menus.clone())?);
        *slot = Some(session.clone());
        Ok(session)
    }
}

impl Drop for WindowsTray {
    fn drop(&mut self) {
        self.menus.clear();
    }
}

impl Tray for WindowsTray {
    fn set_status(&self, status: TrayStatus) -> Result<(), PlatformError> {
        self.session()?.set_status(status)
    }

    fn set_menu(
        &self,
        items: Vec<TrayMenuItem>,
        on_select: MenuCallback,
    ) -> Result<(), PlatformError> {
        self.session()?;
        self.menus.replace(items, on_select);
        Ok(())
    }
}

impl Notify for WindowsTray {
    fn notify(&self, title: &str, body: &str) -> Result<(), PlatformError> {
        self.session()?.notify(title, body)
    }
}

#[cfg(test)]
mod tests {
    use spil_platform::{Capability, CapabilitySet};

    use super::*;

    #[test]
    fn advertises_tray_and_notifications_without_a_desktop() {
        let expected: CapabilitySet = [Capability::Tray, Capability::Notify].into_iter().collect();
        assert_eq!(install(Platform::unsupported()).capabilities(), expected);
    }

    #[test]
    fn shutdown_invalidates_an_open_popup_before_the_pump_exits() {
        let tray = WindowsTray::default();
        let menus = tray.menus.clone();
        let (send, received) = std::sync::mpsc::channel();
        menus.replace(
            vec![TrayMenuItem {
                id: "approve".into(),
                label: "Approve".into(),
            }],
            Arc::new(move |_| send.send(()).unwrap()),
        );
        menus.choose(|_| {
            drop(tray);
            1
        });
        assert!(received.try_recv().is_err());
    }
}
