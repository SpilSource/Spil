#![cfg(windows)]

mod paths;
mod shell;

use std::sync::Arc;

use spil_platform::Platform;

pub use paths::WindowsPaths;
pub use shell::CmdShell;

/// Real `Paths` and `Shell`; the other capabilities stay unsupported until they are implemented.
#[must_use]
pub fn platform() -> Platform {
    Platform::unsupported()
        .with_paths(Arc::new(WindowsPaths::from_env()))
        .with_shell(Arc::new(CmdShell))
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
}
