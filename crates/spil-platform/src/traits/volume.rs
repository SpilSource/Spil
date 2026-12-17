use crate::PlatformError;

pub trait Volume: Send + Sync {
    /// Master volume in `0.0..=1.0`.
    fn volume(&self) -> Result<f32, PlatformError>;
    /// Rejects values outside `0.0..=1.0` with `InvalidArgument`.
    fn set_volume(&self, level: f32) -> Result<(), PlatformError>;
    fn is_muted(&self) -> Result<bool, PlatformError>;
    fn set_muted(&self, muted: bool) -> Result<(), PlatformError>;
}
