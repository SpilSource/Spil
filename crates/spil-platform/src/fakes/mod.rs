//! In-memory recording implementations of every capability, for tests of code
//! that consumes a [`Platform`](crate::Platform).

mod audio;
mod input;
mod system;
mod tray;
mod window;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub use audio::{FakeAudioOut, PlayedSound, RoutedSound};
pub use input::{FakeInput, FakeMedia, FakeVolume, InputEvent, MediaAction};
pub use system::{
    FakeAutostart, FakeNotify, FakePaths, FakeShell, FakeUpdateInstall, Notification,
};
pub use tray::FakeTray;
pub use window::FakeFocusedWindow;

use crate::Platform;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One of each fake. The fields are cheap clones sharing state with the
/// [`Platform`] returned by [`FakePlatform::platform`], so tests can inspect
/// what the code under test did.
#[derive(Debug, Clone)]
pub struct FakePlatform {
    pub shell: FakeShell,
    pub input: FakeInput,
    pub media: FakeMedia,
    pub volume: FakeVolume,
    pub audio_out: FakeAudioOut,
    pub focused_window: FakeFocusedWindow,
    pub tray: FakeTray,
    pub notify: FakeNotify,
    pub autostart: FakeAutostart,
    pub update_install: FakeUpdateInstall,
    pub paths: FakePaths,
}

impl FakePlatform {
    /// `root` is the prefix of every directory the fake `Paths` reports.
    #[must_use]
    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        Self {
            shell: FakeShell::default(),
            input: FakeInput::default(),
            media: FakeMedia::default(),
            volume: FakeVolume::default(),
            audio_out: FakeAudioOut::default(),
            focused_window: FakeFocusedWindow::default(),
            tray: FakeTray::default(),
            notify: FakeNotify::default(),
            autostart: FakeAutostart::default(),
            update_install: FakeUpdateInstall::default(),
            paths: FakePaths::new(root),
        }
    }

    /// A [`Platform`] with every capability backed by these fakes.
    #[must_use]
    pub fn platform(&self) -> Platform {
        Platform::unsupported()
            .with_shell(Arc::new(self.shell.clone()))
            .with_input(Arc::new(self.input.clone()))
            .with_media(Arc::new(self.media.clone()))
            .with_volume(Arc::new(self.volume.clone()))
            .with_audio_out(Arc::new(self.audio_out.clone()))
            .with_focused_window(Arc::new(self.focused_window.clone()))
            .with_tray(Arc::new(self.tray.clone()))
            .with_notify(Arc::new(self.notify.clone()))
            .with_autostart(Arc::new(self.autostart.clone()))
            .with_update_install(Arc::new(self.update_install.clone()))
            .with_paths(Arc::new(self.paths.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Capability, Key, KeyChord};

    #[test]
    fn platform_reports_every_capability_and_shares_state() {
        let fake = FakePlatform::new("/fake");
        let platform = fake.platform();
        assert_eq!(platform.capabilities().len(), Capability::ALL.len());

        platform.input().type_text("hello").unwrap();
        platform
            .input()
            .press_chord(&KeyChord::new(Key::Char('a')))
            .unwrap();
        assert_eq!(
            fake.input.events(),
            vec![
                InputEvent::Text("hello".into()),
                InputEvent::Chord(KeyChord::new(Key::Char('a'))),
            ]
        );
    }
}
