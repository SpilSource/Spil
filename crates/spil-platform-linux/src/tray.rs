use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{MenuItem, Tray};
use spil_platform::{MenuCallback, PlatformError, TrayMenuItem, TrayStatus};

use crate::command::Tool;

pub(super) fn available(busctl: &Tool) -> bool {
    busctl
        .bus_call(&[
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.freedesktop.DBus.Properties",
            "Get",
            "ss",
            "org.kde.StatusNotifierWatcher",
            "IsStatusNotifierHostRegistered",
        ])
        .is_ok_and(|reply| reply.trim() == "v b true")
}

#[derive(Default)]
pub(super) struct LinuxTray(Mutex<Option<Handle<Icon>>>);

impl LinuxTray {
    fn update(&self, change: impl FnOnce(&mut Icon)) -> Result<(), PlatformError> {
        let mut handle = self
            .0
            .lock()
            .map_err(|_| PlatformError::Unavailable("tray lock poisoned".into()))?;
        if let Some(handle) = handle.as_ref() {
            return handle
                .update(change)
                .ok_or_else(|| PlatformError::Unavailable("tray closed".into()));
        }
        let mut icon = Icon::new()?;
        change(&mut icon);
        *handle = Some(
            icon.spawn()
                .map_err(|e| PlatformError::Unavailable(e.to_string()))?,
        );
        Ok(())
    }
}

impl Drop for LinuxTray {
    fn drop(&mut self) {
        if let Ok(Some(handle)) = self.0.get_mut() {
            handle.shutdown().wait();
        }
    }
}

impl spil_platform::Tray for LinuxTray {
    fn set_status(&self, status: TrayStatus) -> Result<(), PlatformError> {
        self.update(|icon| icon.status = status)
    }

    fn set_menu(
        &self,
        items: Vec<TrayMenuItem>,
        on_select: MenuCallback,
    ) -> Result<(), PlatformError> {
        self.update(|icon| icon.replace(items, on_select))
    }
}

struct Icon {
    status: TrayStatus,
    items: Vec<TrayMenuItem>,
    padding: bool,
    on_select: MenuCallback,
    clicks: mpsc::SyncSender<(MenuCallback, String)>,
}

impl Icon {
    fn new() -> std::io::Result<Self> {
        // ksni holds its service lock during activation. A callback can set_menu again.
        let (clicks, rx) = mpsc::sync_channel::<(MenuCallback, String)>(16);
        thread::Builder::new()
            .name("spil-tray".into())
            .spawn(move || {
                for (on_select, id) in rx {
                    on_select(&id);
                }
            })?;
        Ok(Self {
            status: TrayStatus::Offline,
            items: Vec::new(),
            padding: false,
            on_select: Arc::new(|_| {}),
            clicks,
        })
    }

    fn replace(&mut self, items: Vec<TrayMenuItem>, on_select: MenuCallback) {
        // ksni only retires old D-Bus IDs on layout changes. Force one so an
        // in-flight approval click can never select a new item in the same slot.
        if self.items != items {
            self.padding = items.len() == self.items.len() + usize::from(self.padding);
        }
        self.items = items;
        self.on_select = on_select;
    }
}

impl Tray for Icon {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "spil-agent".into()
    }

    fn title(&self) -> String {
        format!("Spil — {:?}", self.status)
    }

    fn icon_name(&self) -> String {
        match self.status {
            TrayStatus::Connected => "network-transmit-receive",
            TrayStatus::Degraded => "network-error",
            TrayStatus::Offline => "network-offline",
        }
        .into()
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut menu = vec![
            StandardItem {
                label: self.title(),
                enabled: false,
                ..Default::default()
            }
            .into(),
        ];
        for item in &self.items {
            let id = item.id.clone();
            menu.push(
                StandardItem {
                    label: item.label.replace('_', "__"),
                    activate: Box::new(move |icon: &mut Self| {
                        if icon.items.iter().any(|entry| entry.id == id) {
                            let _ = icon.clicks.try_send((icon.on_select.clone(), id.clone()));
                        }
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        if self.padding {
            menu.push(
                StandardItem {
                    enabled: false,
                    visible: false,
                    ..Default::default()
                }
                .into(),
            );
        }
        menu
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn primary_click_shows_status_and_the_icon_tracks_connection_changes() {
        let mut icon = Icon::new().unwrap();
        let offline = icon.icon_name();
        icon.status = TrayStatus::Connected;
        assert_ne!(icon.icon_name(), offline);
        assert!(Icon::MENU_ON_ACTIVATE && icon.menu().iter().any(|entry| {
            matches!(entry, MenuItem::Standard(item) if !item.enabled && item.label.contains("Connected"))
        }));
    }

    #[test]
    fn replacements_invalidate_old_clicks_and_dispatch_off_the_service_thread() {
        let mut icon = Icon::new().unwrap();
        let item = |id: &str| TrayMenuItem {
            id: id.into(),
            label: "Approve a_b".into(),
        };
        let (tx, rx) = mpsc::channel();
        let callback: MenuCallback = Arc::new(move |id| {
            tx.send((id.to_owned(), thread::current().id())).unwrap();
        });
        icon.replace(vec![item("first")], callback.clone());
        let first = icon.menu();
        assert!(first.len() >= 2);
        icon.replace(vec![item("second")], callback);
        let second = icon.menu();
        assert_ne!(first.len(), second.len());
        for menu in [first, second] {
            for entry in menu {
                if let ksni::MenuItem::Standard(entry) = entry
                    && entry.enabled
                {
                    assert_eq!(entry.label, "Approve a__b");
                    (entry.activate)(&mut icon);
                }
            }
        }
        let (id, thread_id) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(id, "second");
        assert_ne!(thread_id, thread::current().id());
    }
}
