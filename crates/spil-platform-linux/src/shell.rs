use std::process::Command;

use spil_platform::{PlatformError, Shell};

/// Runs scripts with `sh -c`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShShell;

impl Shell for ShShell {
    fn command(&self, script: &str) -> Result<Command, PlatformError> {
        let mut command = Command::new("sh");
        command.arg("-c").arg(script);
        Ok(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_sh_dash_c() {
        let command = ShShell.command("echo hi").unwrap();
        assert_eq!(command.get_program(), "sh");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["-c", "echo hi"]);
    }

    #[test]
    fn runs_echo_through_the_shell() {
        let output = ShShell
            .command("echo spil && echo \"$((1 + 2))\"")
            .unwrap()
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout), "spil\n3\n");
    }
}
