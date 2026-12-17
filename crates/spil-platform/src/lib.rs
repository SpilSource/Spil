mod capability;
mod error;
#[cfg(any(test, feature = "fakes"))]
pub mod fakes;
mod key;
mod platform;
mod traits;
mod unsupported;

pub use capability::{Capability, CapabilitySet};
pub use error::PlatformError;
pub use key::{Key, KeyChord, Modifier, NamedKey};
pub use platform::Platform;
pub use traits::*;
pub use unsupported::Unsupported;
