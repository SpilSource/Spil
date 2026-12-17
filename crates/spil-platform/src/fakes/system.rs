use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use super::locked;
use crate::{Autostart, Notify, Paths, PlatformError, Shell, UpdateInstall};

/// Records scripts; the returned command is a placeholder that is never meant to run.
#[derive(Debug, Clone, Default)]
pub struct FakeShell {
    scripts: Arc<Mutex<Vec<String>>>,
}

impl FakeShell {
    #[must_use]
    pub fn scripts(&self) -> Vec<String> {
        locked(&self.scripts).clone()
    }
}

impl Shell for FakeShell {
    fn command(&self, script: &str) -> Result<Command, PlatformError> {
        locked(&self.scripts).push(script.to_owned());
        let mut command = Command::new("fake-shell");
        command.arg(script);
        Ok(command)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Default)]
pub struct FakeNotify {
    sent: Arc<Mutex<Vec<Notification>>>,
}

impl FakeNotify {
    #[must_use]
    pub fn sent(&self) -> Vec<Notification> {
        locked(&self.sent).clone()
    }
}

impl Notify for FakeNotify {
    fn notify(&self, title: &str, body: &str) -> Result<(), PlatformError> {
        locked(&self.sent).push(Notification {
            title: title.to_owned(),
            body: body.to_owned(),
        });
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct FakeAutostart {
    enabled: Arc<Mutex<bool>>,
}

impl Autostart for FakeAutostart {
    fn is_enabled(&self) -> Result<bool, PlatformError> {
        Ok(*locked(&self.enabled))
    }

    fn enable(&self) -> Result<(), PlatformError> {
        *locked(&self.enabled) = true;
        Ok(())
    }

    fn disable(&self) -> Result<(), PlatformError> {
        *locked(&self.enabled) = false;
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct FakeUpdateInstall {
    installed: Arc<Mutex<Vec<PathBuf>>>,
}

impl FakeUpdateInstall {
    #[must_use]
    pub fn installed(&self) -> Vec<PathBuf> {
        locked(&self.installed).clone()
    }
}

impl UpdateInstall for FakeUpdateInstall {
    fn replace_running_binary(&self, new: &Path) -> Result<(), PlatformError> {
        locked(&self.installed).push(new.to_owned());
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct FakePaths {
    root: PathBuf,
}

impl FakePaths {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}

impl Paths for FakePaths {
    fn config_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.root.join("config"))
    }

    fn data_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.root.join("data"))
    }

    fn cache_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.root.join("cache"))
    }

    fn log_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.root.join("log"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_records_scripts_and_builds_a_command() {
        let shell = FakeShell::default();
        let command = shell.command("echo hi").unwrap();
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["echo hi"]);
        assert_eq!(shell.scripts(), vec!["echo hi".to_owned()]);
    }

    #[test]
    fn notify_records_notifications() {
        let notify = FakeNotify::default();
        notify.notify("Title", "Body").unwrap();
        assert_eq!(
            notify.sent(),
            vec![Notification {
                title: "Title".into(),
                body: "Body".into()
            }]
        );
    }

    #[test]
    fn autostart_toggles() {
        let autostart = FakeAutostart::default();
        assert!(!autostart.is_enabled().unwrap());
        autostart.enable().unwrap();
        assert!(autostart.is_enabled().unwrap());
        autostart.disable().unwrap();
        assert!(!autostart.is_enabled().unwrap());
    }

    #[test]
    fn update_install_records_paths() {
        let update = FakeUpdateInstall::default();
        update
            .replace_running_binary(Path::new("/tmp/new"))
            .unwrap();
        assert_eq!(update.installed(), vec![PathBuf::from("/tmp/new")]);
    }

    #[test]
    fn paths_live_under_the_root() {
        let paths = FakePaths::new("/fake");
        assert_eq!(paths.config_dir().unwrap(), Path::new("/fake/config"));
        assert_eq!(paths.data_dir().unwrap(), Path::new("/fake/data"));
        assert_eq!(paths.cache_dir().unwrap(), Path::new("/fake/cache"));
        assert_eq!(paths.log_dir().unwrap(), Path::new("/fake/log"));
    }
}
