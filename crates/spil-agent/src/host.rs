use spil_platform::Platform;

#[cfg(target_os = "linux")]
pub(crate) const NAME: &str = "linux";
#[cfg(windows)]
pub(crate) const NAME: &str = "windows";
#[cfg(target_os = "macos")]
pub(crate) const NAME: &str = "macos";
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub(crate) const NAME: &str = "unknown";

#[cfg(target_os = "linux")]
pub(crate) fn platform() -> Platform {
    spil_platform_linux::platform()
}

#[cfg(windows)]
pub(crate) fn platform() -> Platform {
    spil_platform_windows::platform()
}

#[cfg(target_os = "macos")]
pub(crate) fn platform() -> Platform {
    spil_platform_macos::platform()
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub(crate) fn platform() -> Platform {
    Platform::unsupported()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(any(target_os = "linux", windows))]
    fn desktop_hosts_provide_paths_and_shell() {
        use spil_platform::Capability;

        let capabilities = platform().capabilities();
        assert!(capabilities.contains(Capability::Paths));
        assert!(capabilities.contains(Capability::Shell));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn macos_host_is_a_stub() {
        assert!(platform().capabilities().is_empty());
    }

    #[test]
    fn name_is_not_empty() {
        assert!(!NAME.is_empty());
    }
}
