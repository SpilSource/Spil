use crate::PlatformError;

pub trait Media: Send + Sync {
    fn play_pause(&self) -> Result<(), PlatformError>;
    fn next(&self) -> Result<(), PlatformError>;
    fn previous(&self) -> Result<(), PlatformError>;
    fn stop(&self) -> Result<(), PlatformError>;
}
