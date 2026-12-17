use std::os::windows::process::CommandExt;
use std::process::Command;

use spil_platform::{PlatformError, Shell};

/// Runs scripts with `cmd /C`.
///
/// The script is passed to `cmd` verbatim (`raw_arg`) instead of going through Rust's
/// argument quoting, because `cmd` does not follow the `CommandLineToArgvW` rules. The
/// caller is therefore responsible for `cmd` syntax: metacharacters such as `&`, `|`, `^`
/// and `%` keep their meaning, and a script that starts with a quote may have its outer
/// quotes stripped by `cmd`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CmdShell;

impl Shell for CmdShell {
    fn command(&self, script: &str) -> Result<Command, PlatformError> {
        let mut command = Command::new("cmd");
        command.arg("/C").raw_arg(script);
        Ok(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_cmd_slash_c() {
        let command = CmdShell.command("echo hi").unwrap();
        assert_eq!(command.get_program(), "cmd");
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["/C", "echo hi"]);
    }

    #[test]
    fn runs_echo_through_the_shell() {
        let output = CmdShell.command("echo spil").unwrap().output().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "spil");
    }

    #[test]
    fn quotes_reach_cmd_unescaped() {
        let output = CmdShell.command(r#"echo "a b""#).unwrap().output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), r#""a b""#);
    }
}
