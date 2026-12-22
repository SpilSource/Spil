#![cfg(target_os = "linux")]

mod command;
mod focus;
mod input;
mod paths;
mod shell;
mod tray;
mod voice;
mod volume;

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::Arc;

use spil_platform::{AudioOut, FocusedWindow, Platform};

use command::Tool;
pub use paths::LinuxPaths;
pub use shell::ShShell;

/// Probe the current desktop session without installing a tray or sending input.
#[must_use]
pub fn platform() -> Platform {
    let path = env::var_os("PATH").unwrap_or_default();
    let platform = probe(
        &path,
        input::keyboard_available,
        focus::event_socket(),
        volume::pulse_server(),
    );
    let board = spil_audio::Soundboard::new(
        spil_audio::Backend::PipeWire,
        voice::Voice {
            dump: Tool::find(&path, "pw-dump"),
            mixer: Tool::find(&path, "wpctl"),
        },
    );
    if board.routes().is_ok() {
        platform.with_audio_out(Arc::new(board))
    } else {
        platform
    }
}

fn probe(
    path: &OsStr,
    keyboard: impl FnOnce() -> bool,
    events: Option<PathBuf>,
    pulse: Option<OsString>,
) -> Platform {
    let find = |name| Tool::find(path, name);
    let mut platform = Platform::unsupported()
        .with_paths(Arc::new(LinuxPaths::from_env()))
        .with_shell(Arc::new(ShShell));
    if let Some(playerctl) = find("playerctl")
        && playerctl.run(&["--list-all"]).is_ok()
    {
        platform = platform.with_media(Arc::new(command::Playerctl(playerctl)));
    }
    let pactl = find("pactl")
        .zip(pulse)
        .map(|(tool, server)| tool.with_env("PULSE_SERVER", server));
    if let Some(wpctl) = find("wpctl")
        && let Some(mixer) = volume::Mixer::probe(wpctl, pactl)
    {
        platform = platform.with_volume(Arc::new(mixer));
    }
    if let Some(hyprctl) = find("hyprctl")
        && let Some(events) = events
    {
        let focus = focus::Hyprland { hyprctl, events };
        if focus.current().is_ok() {
            platform = platform.with_focused_window(Arc::new(focus));
        }
    }
    if let Some(wtype) = find("wtype")
        && keyboard()
    {
        platform = platform.with_input(Arc::new(input::Wtype(wtype)));
    }
    if let Some(busctl) = find("busctl") {
        if tray::available(&busctl) {
            platform = platform.with_tray(Arc::new(tray::LinuxTray::default()));
        }
        if let Some(notify) = find("notify-send")
            && command::notifications_available(&busctl)
        {
            platform = platform.with_notify(Arc::new(command::NotifySend(notify)));
        }
    }
    platform
}

#[cfg(test)]
mod tests;
