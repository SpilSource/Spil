use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{
    AudioDevice, AudioDeviceId, AudioOut, Autostart, Capability, FocusCallback, FocusedWindow,
    Input, KeyChord, Media, MenuCallback, Notify, Paths, PlatformError, Playback, Shell,
    Subscription, Tray, TrayMenuItem, TrayStatus, UpdateInstall, Volume, WindowInfo,
};

/// Implements every capability by failing with [`PlatformError::Unsupported`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Unsupported;

fn unsupported<T>(capability: Capability) -> Result<T, PlatformError> {
    Err(PlatformError::Unsupported { capability })
}

impl Shell for Unsupported {
    fn command(&self, _script: &str) -> Result<Command, PlatformError> {
        unsupported(Capability::Shell)
    }
}

impl Input for Unsupported {
    fn press_chord(&self, _chord: &KeyChord) -> Result<(), PlatformError> {
        unsupported(Capability::Input)
    }

    fn type_text(&self, _text: &str) -> Result<(), PlatformError> {
        unsupported(Capability::Input)
    }
}

impl Media for Unsupported {
    fn play_pause(&self) -> Result<(), PlatformError> {
        unsupported(Capability::Media)
    }

    fn next(&self) -> Result<(), PlatformError> {
        unsupported(Capability::Media)
    }

    fn previous(&self) -> Result<(), PlatformError> {
        unsupported(Capability::Media)
    }

    fn stop(&self) -> Result<(), PlatformError> {
        unsupported(Capability::Media)
    }
}

impl Volume for Unsupported {
    fn volume(&self) -> Result<f32, PlatformError> {
        unsupported(Capability::Volume)
    }

    fn set_volume(&self, _level: f32) -> Result<(), PlatformError> {
        unsupported(Capability::Volume)
    }

    fn is_muted(&self) -> Result<bool, PlatformError> {
        unsupported(Capability::Volume)
    }

    fn set_muted(&self, _muted: bool) -> Result<(), PlatformError> {
        unsupported(Capability::Volume)
    }
}

impl AudioOut for Unsupported {
    fn play_sound(
        &self,
        _bytes: &[u8],
        _monitor: f32,
        _mic: f32,
        _duck: bool,
    ) -> Result<(), PlatformError> {
        unsupported(Capability::AudioOut)
    }

    fn routes(&self) -> Result<(bool, bool), PlatformError> {
        unsupported(Capability::AudioOut)
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, PlatformError> {
        unsupported(Capability::AudioOut)
    }

    fn play(
        &self,
        _device: &AudioDeviceId,
        _asset: &Path,
    ) -> Result<Box<dyn Playback>, PlatformError> {
        unsupported(Capability::AudioOut)
    }
}

impl FocusedWindow for Unsupported {
    fn current(&self) -> Result<Option<WindowInfo>, PlatformError> {
        unsupported(Capability::FocusedWindow)
    }

    fn watch(&self, _on_change: FocusCallback) -> Result<Subscription, PlatformError> {
        unsupported(Capability::FocusedWindow)
    }
}

impl Tray for Unsupported {
    fn set_status(&self, _status: TrayStatus) -> Result<(), PlatformError> {
        unsupported(Capability::Tray)
    }

    fn set_menu(
        &self,
        _items: Vec<TrayMenuItem>,
        _on_select: MenuCallback,
    ) -> Result<(), PlatformError> {
        unsupported(Capability::Tray)
    }
}

impl Notify for Unsupported {
    fn notify(&self, _title: &str, _body: &str) -> Result<(), PlatformError> {
        unsupported(Capability::Notify)
    }
}

impl Autostart for Unsupported {
    fn is_enabled(&self) -> Result<bool, PlatformError> {
        unsupported(Capability::Autostart)
    }

    fn enable(&self) -> Result<(), PlatformError> {
        unsupported(Capability::Autostart)
    }

    fn disable(&self) -> Result<(), PlatformError> {
        unsupported(Capability::Autostart)
    }
}

impl UpdateInstall for Unsupported {
    fn replace_running_binary(&self, _new: &Path) -> Result<(), PlatformError> {
        unsupported(Capability::UpdateInstall)
    }
}

impl Paths for Unsupported {
    fn config_dir(&self) -> Result<PathBuf, PlatformError> {
        unsupported(Capability::Paths)
    }

    fn data_dir(&self) -> Result<PathBuf, PlatformError> {
        unsupported(Capability::Paths)
    }

    fn cache_dir(&self) -> Result<PathBuf, PlatformError> {
        unsupported(Capability::Paths)
    }

    fn log_dir(&self) -> Result<PathBuf, PlatformError> {
        unsupported(Capability::Paths)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;
    use std::sync::Arc;

    use super::*;
    use crate::{Key, KeyChord};

    fn assert_unsupported<T: std::fmt::Debug>(
        result: Result<T, PlatformError>,
        expected: Capability,
    ) {
        match result {
            Err(PlatformError::Unsupported { capability }) => assert_eq!(capability, expected),
            other => panic!("expected Unsupported({expected}), got {other:?}"),
        }
    }

    #[test]
    fn every_trait_reports_its_own_capability() {
        let u = Unsupported;
        assert_unsupported::<Command>(Shell::command(&u, "echo"), Capability::Shell);
        let chord = KeyChord::new(Key::Char('a'));
        assert_unsupported(u.press_chord(&chord), Capability::Input);
        assert_unsupported(u.type_text("hi"), Capability::Input);
        assert_unsupported(u.play_pause(), Capability::Media);
        assert_unsupported(u.next(), Capability::Media);
        assert_unsupported(u.previous(), Capability::Media);
        assert_unsupported(Media::stop(&u), Capability::Media);
        assert_unsupported(u.volume(), Capability::Volume);
        assert_unsupported(u.set_volume(0.5), Capability::Volume);
        assert_unsupported(u.is_muted(), Capability::Volume);
        assert_unsupported(u.set_muted(true), Capability::Volume);
        assert_unsupported(u.list_devices(), Capability::AudioOut);
        assert_unsupported(u.routes(), Capability::AudioOut);
        assert_unsupported(u.play_sound(b"sound", 1., 1., false), Capability::AudioOut);
        assert_unsupported(
            u.play(&AudioDeviceId("d".into()), Path::new("a.wav"))
                .map(|_| ()),
            Capability::AudioOut,
        );
        assert_unsupported(u.current(), Capability::FocusedWindow);
        assert_unsupported(
            u.watch(Arc::new(|_| {})).map(|_| ()),
            Capability::FocusedWindow,
        );
        assert_unsupported(u.set_status(TrayStatus::Offline), Capability::Tray);
        assert_unsupported(u.set_menu(Vec::new(), Arc::new(|_| {})), Capability::Tray);
        assert_unsupported(u.notify("t", "b"), Capability::Notify);
        assert_unsupported(u.is_enabled(), Capability::Autostart);
        assert_unsupported(u.enable(), Capability::Autostart);
        assert_unsupported(u.disable(), Capability::Autostart);
        assert_unsupported(
            u.replace_running_binary(Path::new("x")),
            Capability::UpdateInstall,
        );
        assert_unsupported(u.config_dir(), Capability::Paths);
        assert_unsupported(u.data_dir(), Capability::Paths);
        assert_unsupported(u.cache_dir(), Capability::Paths);
        assert_unsupported(u.log_dir(), Capability::Paths);
    }
}
