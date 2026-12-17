use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::locked;
use crate::{AudioDevice, AudioDeviceId, AudioOut, PlatformError, Playback};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayedSound {
    pub device: AudioDeviceId,
    pub asset: PathBuf,
    pub stopped: bool,
}

#[derive(Debug, Clone)]
pub struct FakeAudioOut {
    devices: Arc<Vec<AudioDevice>>,
    played: Arc<Mutex<Vec<PlayedSound>>>,
}

impl FakeAudioOut {
    #[must_use]
    pub fn with_devices(devices: Vec<AudioDevice>) -> Self {
        Self {
            devices: Arc::new(devices),
            played: Arc::default(),
        }
    }

    #[must_use]
    pub fn played(&self) -> Vec<PlayedSound> {
        locked(&self.played).clone()
    }
}

impl Default for FakeAudioOut {
    fn default() -> Self {
        Self::with_devices(vec![AudioDevice {
            id: AudioDeviceId("default".into()),
            name: "Default output".into(),
            is_default: true,
        }])
    }
}

#[derive(Debug)]
struct FakePlayback {
    index: usize,
    played: Arc<Mutex<Vec<PlayedSound>>>,
}

impl Playback for FakePlayback {
    fn stop(&self) -> Result<(), PlatformError> {
        if let Some(sound) = locked(&self.played).get_mut(self.index) {
            sound.stopped = true;
        }
        Ok(())
    }
}

impl AudioOut for FakeAudioOut {
    fn list_devices(&self) -> Result<Vec<AudioDevice>, PlatformError> {
        Ok(self.devices.as_ref().clone())
    }

    fn play(
        &self,
        device: &AudioDeviceId,
        asset: &Path,
    ) -> Result<Box<dyn Playback>, PlatformError> {
        if !self.devices.iter().any(|d| &d.id == device) {
            return Err(PlatformError::InvalidArgument(format!(
                "unknown audio device `{}`",
                device.0
            )));
        }
        let mut played = locked(&self.played);
        played.push(PlayedSound {
            device: device.clone(),
            asset: asset.to_owned(),
            stopped: false,
        });
        Ok(Box::new(FakePlayback {
            index: played.len() - 1,
            played: Arc::clone(&self.played),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn device(id: &str) -> AudioDeviceId {
        AudioDeviceId(id.into())
    }

    #[test]
    fn lists_configured_devices() {
        let audio = FakeAudioOut::with_devices(vec![AudioDevice {
            id: device("hdmi"),
            name: "HDMI".into(),
            is_default: true,
        }]);
        assert_eq!(audio.list_devices().unwrap()[0].name, "HDMI");
    }

    #[test]
    fn play_records_sound_and_stop_marks_it() {
        let audio = FakeAudioOut::default();
        let default = audio.list_devices().unwrap()[0].id.clone();
        let handle = audio.play(&default, Path::new("ding.wav")).unwrap();
        assert!(!audio.played()[0].stopped);
        handle.stop().unwrap();
        let played = audio.played();
        assert_eq!(played[0].asset, Path::new("ding.wav"));
        assert_eq!(played[0].device, default);
        assert!(played[0].stopped);
    }

    #[test]
    fn unknown_device_is_rejected() {
        let audio = FakeAudioOut::default();
        let result = audio.play(&device("nope"), Path::new("a.wav"));
        assert!(matches!(result, Err(PlatformError::InvalidArgument(_))));
        assert!(audio.played().is_empty());
    }
}
