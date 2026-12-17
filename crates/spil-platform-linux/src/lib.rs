#![cfg(target_os = "linux")]

mod paths;
mod shell;

use std::sync::Arc;

use spil_platform::Platform;

pub use paths::LinuxPaths;
pub use shell::ShShell;

/// Real `Paths` and `Shell`; the other capabilities stay unsupported until they are implemented.
#[must_use]
pub fn platform() -> Platform {
    Platform::unsupported()
        .with_paths(Arc::new(LinuxPaths::from_env()))
        .with_shell(Arc::new(ShShell))
}

#[cfg(test)]
mod tests {
    use spil_platform::{Capability, CapabilitySet};

    use super::*;

    #[test]
    fn reports_only_paths_and_shell() {
        let expected: CapabilitySet = [Capability::Paths, Capability::Shell].into_iter().collect();
        assert_eq!(platform().capabilities(), expected);
    }

    #[test]
    fn other_capabilities_are_unsupported() {
        assert!(
            platform()
                .media()
                .play_pause()
                .unwrap_err()
                .is_unsupported()
        );
    }
}
