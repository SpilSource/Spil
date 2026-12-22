#![cfg(any(windows, test))]

#[cfg(windows)]
mod focus;
#[cfg(windows)]
mod input;
mod keys;
mod mixer;
#[cfg(windows)]
mod paths;
#[cfg(windows)]
mod process;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod volume;

#[cfg(windows)]
use std::sync::Arc;

#[cfg(windows)]
use spil_platform::Platform;

#[cfg(windows)]
pub use paths::WindowsPaths;
#[cfg(windows)]
pub use shell::CmdShell;

#[cfg(windows)]
#[must_use]
pub fn platform() -> Platform {
    let platform = Platform::unsupported()
        .with_paths(Arc::new(WindowsPaths::from_env()))
        .with_shell(Arc::new(CmdShell))
        .with_input(Arc::new(input::Keyboard))
        .with_media(Arc::new(input::Keyboard))
        .with_volume(Arc::new(volume::CoreAudio))
        .with_audio_out(Arc::new(spil_audio::Soundboard::new(
            spil_audio::Backend::Wasapi,
            volume::CoreAudio,
        )))
        .with_focused_window(Arc::new(focus::Foreground));
    tray::install(platform)
}

#[cfg(all(test, windows))]
mod tests {
    use spil_platform::{Capability, CapabilitySet};

    use super::*;

    #[test]
    fn reports_windows_capabilities() {
        let expected: CapabilitySet = [
            Capability::Paths,
            Capability::Shell,
            Capability::Input,
            Capability::Media,
            Capability::Volume,
            Capability::AudioOut,
            Capability::FocusedWindow,
            Capability::Tray,
            Capability::Notify,
        ]
        .into_iter()
        .collect();
        assert_eq!(platform().capabilities(), expected);
        assert!(platform().volume().supports_app_volume());
    }
}
