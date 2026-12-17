use crate::PlatformError;

pub trait Notify: Send + Sync {
    fn notify(&self, title: &str, body: &str) -> Result<(), PlatformError>;
}
