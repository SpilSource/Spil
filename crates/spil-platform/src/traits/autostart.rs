use crate::PlatformError;

pub trait Autostart: Send + Sync {
    fn is_enabled(&self) -> Result<bool, PlatformError>;
    fn enable(&self) -> Result<(), PlatformError>;
    fn disable(&self) -> Result<(), PlatformError>;
}
