use std::fmt;
use std::sync::Arc;

use crate::{
    AudioOut, Autostart, Capability, CapabilitySet, FocusedWindow, Input, Media, Notify, Paths,
    Shell, Tray, Unsupported, UpdateInstall, Volume,
};

macro_rules! platform_bundle {
    ($($field:ident: $trait:ident => $capability:ident, $with:ident;)+) => {
        /// One implementation per capability. Slots nobody filled hold [`Unsupported`]
        /// and are left out of [`Platform::capabilities`].
        #[derive(Clone)]
        pub struct Platform {
            real: CapabilitySet,
            $($field: Arc<dyn $trait>,)+
        }

        impl Platform {
            /// Every capability is [`Unsupported`].
            #[must_use]
            pub fn unsupported() -> Self {
                Self {
                    real: CapabilitySet::empty(),
                    $($field: Arc::new(Unsupported),)+
                }
            }

            $(
                #[must_use]
                pub fn $with(mut self, implementation: Arc<dyn $trait>) -> Self {
                    self.$field = implementation;
                    self.real.insert(Capability::$capability);
                    self
                }

                #[must_use]
                pub fn $field(&self) -> &Arc<dyn $trait> {
                    &self.$field
                }
            )+
        }
    };
}

platform_bundle! {
    shell: Shell => Shell, with_shell;
    input: Input => Input, with_input;
    media: Media => Media, with_media;
    volume: Volume => Volume, with_volume;
    audio_out: AudioOut => AudioOut, with_audio_out;
    focused_window: FocusedWindow => FocusedWindow, with_focused_window;
    tray: Tray => Tray, with_tray;
    notify: Notify => Notify, with_notify;
    autostart: Autostart => Autostart, with_autostart;
    update_install: UpdateInstall => UpdateInstall, with_update_install;
    paths: Paths => Paths, with_paths;
}

impl Platform {
    /// The capabilities backed by a real implementation.
    #[must_use]
    pub fn capabilities(&self) -> CapabilitySet {
        self.real.clone()
    }
}

impl fmt::Debug for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Platform")
            .field("capabilities", &self.real)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::PlatformError;

    struct EchoShell;

    impl Shell for EchoShell {
        fn command(&self, script: &str) -> Result<Command, PlatformError> {
            let mut command = Command::new("echo");
            command.arg(script);
            Ok(command)
        }
    }

    #[test]
    fn unsupported_platform_reports_nothing() {
        let platform = Platform::unsupported();
        assert!(platform.capabilities().is_empty());
        assert!(platform.shell().command("x").unwrap_err().is_unsupported());
    }

    #[test]
    fn installing_an_implementation_reports_its_capability() {
        let platform = Platform::unsupported().with_shell(Arc::new(EchoShell));
        let expected: CapabilitySet = [Capability::Shell].into_iter().collect();
        assert_eq!(platform.capabilities(), expected);
        assert!(platform.shell().command("x").is_ok());
        assert!(platform.paths().config_dir().unwrap_err().is_unsupported());
    }

    #[test]
    fn platform_is_shareable_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Platform>();
    }
}
