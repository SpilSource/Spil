use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use spil_platform::{Media, Notify, PlatformError};

pub(super) struct Tool {
    path: PathBuf,
    env: Option<(&'static str, OsString)>,
}

impl Tool {
    pub(super) fn find(path: &OsStr, name: &'static str) -> Option<Self> {
        env::split_paths(path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(name))
            .find(|file| {
                file.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
            .map(|path| Self { path, env: None })
    }

    pub(super) fn with_env(mut self, name: &'static str, value: OsString) -> Self {
        self.env = Some((name, value));
        self
    }

    pub(super) fn run(&self, args: &[&str]) -> Result<(), PlatformError> {
        self.output(args).map(drop)
    }

    pub(super) fn output(&self, args: &[&str]) -> Result<String, PlatformError> {
        let mut command = Command::new(&self.path);
        command.env_remove("SPIL_AGENT_TOKEN");
        if let Some((name, value)) = &self.env {
            command.env(name, value);
        }
        let result = command.args(args).stderr(Stdio::null()).output()?;
        if !result.status.success() {
            return Err(PlatformError::Unavailable(format!(
                "{} failed ({})",
                self.path.display(),
                result.status
            )));
        }
        String::from_utf8(result.stdout)
            .map_err(|_| PlatformError::Unavailable("invalid command output".into()))
    }

    pub(super) fn bus_call(&self, call: &[&str]) -> Result<String, PlatformError> {
        let mut args = vec!["--user", "--auto-start=no", "--timeout=2s", "call"];
        args.extend_from_slice(call);
        self.output(&args)
    }
}

pub(super) struct Playerctl(pub(super) Tool);

impl Media for Playerctl {
    fn play_pause(&self) -> Result<(), PlatformError> {
        self.0.run(&["play-pause"])
    }

    fn next(&self) -> Result<(), PlatformError> {
        self.0.run(&["next"])
    }

    fn previous(&self) -> Result<(), PlatformError> {
        self.0.run(&["previous"])
    }

    fn stop(&self) -> Result<(), PlatformError> {
        self.0.run(&["stop"])
    }
}

pub(super) fn notifications_available(busctl: &Tool) -> bool {
    busctl
        .bus_call(&[
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "GetCapabilities",
        ])
        .is_ok_and(|reply| reply.starts_with("as "))
}

pub(super) struct NotifySend(pub(super) Tool);

impl Notify for NotifySend {
    fn notify(&self, title: &str, body: &str) -> Result<(), PlatformError> {
        // notify-send decodes C escapes; notification servers may interpret markup.
        let body = body
            .replace('\\', "\\\\")
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        self.0.run(&["--", title, &body])
    }
}
