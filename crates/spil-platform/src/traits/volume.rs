use crate::{Capability, PlatformError};

pub trait Volume: Send + Sync {
    /// Master volume in `0.0..=1.0`.
    fn volume(&self) -> Result<f32, PlatformError>;
    /// Rejects values outside `0.0..=1.0` with `InvalidArgument`.
    fn set_volume(&self, level: f32) -> Result<(), PlatformError>;
    fn is_muted(&self) -> Result<bool, PlatformError>;
    fn set_muted(&self, muted: bool) -> Result<(), PlatformError>;

    /// Application sessions may need a separate backend from the master device.
    fn supports_app_volume(&self) -> bool {
        false
    }

    fn set_app_volume(&self, _app: &str, _level: f32) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            capability: Capability::Volume,
        })
    }

    fn set_app_muted(&self, _app: &str, _muted: bool) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            capability: Capability::Volume,
        })
    }
}
