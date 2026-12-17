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
    fn list_devices(&self) -> Result<Vec<AudioDevice>, PlatformError>;
    fn play(
        &self,
        device: &AudioDeviceId,
        asset: &Path,
    ) -> Result<Box<dyn Playback>, PlatformError>;
}
