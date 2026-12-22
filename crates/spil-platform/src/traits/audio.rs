use std::path::Path;

use crate::PlatformError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AudioDeviceId(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: AudioDeviceId,
    pub name: String,
    pub is_default: bool,
}

/// Control over a sound started by [`AudioOut::play`].
pub trait Playback: Send + Sync {
    fn stop(&self) -> Result<(), PlatformError>;
}

pub trait AudioOut: Send + Sync {
    /// Play verified sound bytes and wait for every enabled output to drain.
    /// Gains are linear, in 0..=1; zero disables that route. `duck` requests
    /// temporary attenuation of the voice mixed into the virtual microphone.
    fn play_sound(
        &self,
        bytes: &[u8],
        monitor: f32,
        mic: f32,
        duck: bool,
    ) -> Result<(), PlatformError>;

    /// Current availability of (monitor, virtual microphone).
    fn routes(&self) -> Result<(bool, bool), PlatformError>;

    fn list_devices(&self) -> Result<Vec<AudioDevice>, PlatformError>;
    fn play(
        &self,
        device: &AudioDeviceId,
        asset: &Path,
    ) -> Result<Box<dyn Playback>, PlatformError>;
}
