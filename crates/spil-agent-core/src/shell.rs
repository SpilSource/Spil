use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::AgentError;

pub(super) fn run(mut command: Command, timeout: Duration) -> Result<(), AgentError> {
    let start = Instant::now();
    let mut child = command
        .env_remove("SPIL_AGENT_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| AgentError::Failed)?;
    let error = loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(AgentError::Failed),
            Ok(None) if start.elapsed() >= timeout => break AgentError::Timeout,
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => break AgentError::Failed,
        }
    };
    if child.kill().is_ok() {
        let _ = child.wait();
    }
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn timeout_terminates_a_blocking_command() {
        #[cfg(unix)]
        let mut command = Command::new("sleep");
        #[cfg(unix)]
        command.arg("10");
        #[cfg(windows)]
        let mut command = Command::new("ping.exe");
        #[cfg(windows)]
        command.args(["-n", "11", "127.0.0.1"]);
        let start = Instant::now();
        let result = run(command, Duration::from_millis(100));
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}
