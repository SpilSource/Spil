use std::env;
use std::io::{BufRead, BufReader};
use std::net::Shutdown;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde::Deserialize;
use spil_platform::{FocusCallback, FocusedWindow, PlatformError, Subscription, WindowInfo};

use crate::command::Tool;

pub(super) fn event_socket() -> Option<PathBuf> {
    let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    let instance = env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if !runtime.is_absolute() || instance.is_empty() || instance.contains('/') {
        return None;
    }
    let socket = runtime.join("hypr").join(instance).join(".socket2.sock");
    socket
        .metadata()
        .ok()?
        .file_type()
        .is_socket()
        .then_some(socket)
}

pub(super) struct Hyprland {
    pub(super) hyprctl: Tool,
    pub(super) events: PathBuf,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ActiveWindow {
    Window { class: String, title: String },
    None(Empty),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

impl FocusedWindow for Hyprland {
    fn current(&self) -> Result<Option<WindowInfo>, PlatformError> {
        let output = self.hyprctl.output(&["-j", "activewindow"])?;
        match serde_json::from_str(&output) {
            Ok(ActiveWindow::Window { class, title }) => Ok(Some(WindowInfo {
                process_name: class,
                title,
            })),
            Ok(ActiveWindow::None(_)) => Ok(None),
            Err(_) => Err(PlatformError::Unavailable(
                "invalid hyprctl active window".into(),
            )),
        }
    }

    fn watch(&self, on_change: FocusCallback) -> Result<Subscription, PlatformError> {
        let socket = UnixStream::connect(&self.events)?;
        let reader = BufReader::new(socket.try_clone()?);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        thread::Builder::new()
            .name("spil-focus".into())
            .spawn(move || {
                for line in reader.split(b'\n').map_while(Result::ok) {
                    if cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    let line = String::from_utf8_lossy(&line);
                    if let Some((class, title)) = line
                        .strip_prefix("activewindow>>")
                        .and_then(|event| event.split_once(','))
                    {
                        on_change(
                            (!class.is_empty() || !title.is_empty()).then(|| WindowInfo {
                                process_name: class.into(),
                                title: title.into(),
                            }),
                        );
                    }
                }
            })?;
        Ok(Subscription::new(move || {
            // Wake a blocked read even if the subscription is dropped by its own callback.
            stop.store(true, Ordering::Release);
            let _ = socket.shutdown(Shutdown::Both);
        }))
    }
}
