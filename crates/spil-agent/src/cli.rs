use std::{net::SocketAddr, path::PathBuf};

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand};
use spil_protocol::SecretString;

#[derive(Debug, Parser)]
#[command(name = "spil-agent", version, about = "Spil agent")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Print which platform capabilities this machine supports
    Capabilities {
        /// Emit JSON instead of text
        #[arg(long)]
        json: bool,
    },
    /// Connect to the local hub using SPIL_AGENT_TOKEN
    Run(Run),
}

#[derive(Debug, Args)]
pub(crate) struct Run {
    /// Machine ID configured on the hub
    #[arg(long, value_parser = machine_id, allow_hyphen_values = true)]
    pub(crate) machine: String,
    /// Numeric loopback address and port
    #[arg(long, default_value = "127.0.0.1:7420", value_parser = loopback)]
    pub(crate) hub: SocketAddr,
    /// Enable locally approved shell commands
    #[arg(long)]
    pub(crate) allow_shell: bool,
    /// Enable locally approved text and keystrokes
    #[arg(long)]
    pub(crate) allow_input: bool,
    /// Override the platform data directory for local approvals
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
}

fn machine_id(value: &str) -> Result<String> {
    ensure!(
        (1..=64).contains(&value.len())
            && value
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-')),
        "expected 1–64 lowercase letters, digits, underscores or hyphens"
    );
    Ok(value.into())
}

fn loopback(value: &str) -> Result<SocketAddr> {
    let addr: SocketAddr = value.parse().context("expected IP:port")?;
    ensure!(addr.ip().is_loopback(), "hub must be on loopback");
    Ok(addr)
}

pub(crate) fn token() -> Result<SecretString> {
    let token = std::env::var("SPIL_AGENT_TOKEN")
        .ok()
        .context("SPIL_AGENT_TOKEN is required")?;
    ensure!(
        (32..=128).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric()),
        "SPIL_AGENT_TOKEN must contain 32–128 ASCII letters or digits"
    );
    Ok(SecretString::new(token))
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn capabilities_defaults_to_human_output() {
        let cli = Cli::try_parse_from(["spil-agent", "capabilities"]).unwrap();
        assert!(matches!(cli.command, Command::Capabilities { json: false }));
    }

    #[test]
    fn capabilities_json_flag() {
        let cli = Cli::try_parse_from(["spil-agent", "capabilities", "--json"]).unwrap();
        assert!(matches!(cli.command, Command::Capabilities { json: true }));
    }

    #[test]
    fn a_subcommand_is_required() {
        assert!(Cli::try_parse_from(["spil-agent"]).is_err());
    }

    #[test]
    fn run_requires_a_valid_machine_id() {
        assert!(Cli::try_parse_from(["spil-agent", "run"]).is_err());
        for id in ["", "Desk", "a.b", "a/b", "é", "a b", &"z".repeat(65)] {
            assert!(Cli::try_parse_from(["spil-agent", "run", "--machine", id]).is_err());
        }
        for id in ["p", "desk_pc-1", "-pc", "_desk", &"z".repeat(64)] {
            assert!(Cli::try_parse_from(["spil-agent", "run", "--machine", id]).is_ok());
        }
    }

    #[test]
    fn hub_must_be_a_numeric_loopback_address() {
        let parse =
            |hub| Cli::try_parse_from(["spil-agent", "run", "--machine", "pc", "--hub", hub]);
        for bad in [
            "localhost:7420",
            "0.0.0.0:7420",
            "192.168.1.1:7420",
            "[::]:7420",
            "ws://127.0.0.1:7420/agent",
        ] {
            assert!(parse(bad).is_err());
        }
        assert!(parse("127.0.0.2:7430").is_ok());
        assert!(parse("[::1]:7420").is_ok());
    }

    #[test]
    fn run_defaults_are_local_and_opt_ins_are_independent() {
        let parse = |extra: &[&str]| {
            let args = ["spil-agent", "run", "--machine", "pc"];
            let cli = Cli::try_parse_from(args.iter().chain(extra)).unwrap();
            let Command::Run(run) = cli.command else {
                unreachable!()
            };
            run
        };
        let defaults = parse(&[]);
        assert_eq!(defaults.hub.to_string(), "127.0.0.1:7420");
        assert!(defaults.data_dir.is_none());
        assert!(!defaults.allow_shell && !defaults.allow_input);
        let shell = parse(&["--allow-shell", "--data-dir", "local"]);
        assert!(shell.allow_shell && !shell.allow_input);
        assert_eq!(shell.data_dir, Some("local".into()));
        let input = parse(&["--allow-input"]);
        assert!(input.allow_input && !input.allow_shell);
    }
}
