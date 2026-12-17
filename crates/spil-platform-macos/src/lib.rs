use spil_platform::Platform;

/// macOS is compile-only in v1: every capability is unsupported.
#[must_use]
pub fn platform() -> Platform {
    Platform::unsupported()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_supported_yet() {
        assert!(platform().capabilities().is_empty());
    }

    #[test]
    fn every_capability_fails_as_unsupported() {
        let platform = platform();
        assert!(
            platform
                .shell()
                .command("true")
                .unwrap_err()
                .is_unsupported()
        );
        assert!(
            platform
                .input()
                .type_text("x")
                .unwrap_err()
                .is_unsupported()
        );
        assert!(platform.media().play_pause().unwrap_err().is_unsupported());
        assert!(platform.volume().volume().unwrap_err().is_unsupported());
        assert!(
            platform
                .audio_out()
                .list_devices()
                .unwrap_err()
                .is_unsupported()
        );
        assert!(
            platform
                .focused_window()
                .current()
                .unwrap_err()
                .is_unsupported()
        );
        assert!(
            platform
                .tray()
                .set_status(spil_platform::TrayStatus::Offline)
                .unwrap_err()
                .is_unsupported()
        );
        assert!(
            platform
                .notify()
                .notify("t", "b")
                .unwrap_err()
                .is_unsupported()
        );
        assert!(
            platform
                .autostart()
                .is_enabled()
                .unwrap_err()
                .is_unsupported()
        );
        assert!(
            platform
                .update_install()
                .replace_running_binary(std::path::Path::new("x"))
                .unwrap_err()
                .is_unsupported()
        );
        assert!(platform.paths().config_dir().unwrap_err().is_unsupported());
    }
}
