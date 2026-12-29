use std::{
    io::{self, BufRead, Read},
    net::SocketAddr,
    path::PathBuf,
    str::FromStr,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand};
use rustls::pki_types::{DnsName, ServerName};
use spil_protocol::SecretString;

#[derive(Debug, Parser)]
#[command(name = "spil-agent", version, about = "Spil agent")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Activate one saved button with the paired PC identity
    Press(crate::press::Press),
    /// Generate local desktop shortcuts and hotkeys
    Shortcuts(crate::shortcuts::Shortcuts),
    /// Print which platform capabilities this machine supports
    Capabilities {
        /// Emit JSON instead of text
        #[arg(long)]
        json: bool,
    },
    /// Find Spil hubs via mDNS. Verify fingerprints against the hub before pairing.
    Discover,
    /// Pair with a pinned hub using a six-digit PIN read from stdin
    Pair(Pair),
    /// Connect using stored credentials or a local SPIL_AGENT_TOKEN
    Run(Run),
}

#[derive(Debug, Args)]
pub(crate) struct Pair {
    /// Machine ID configured on the hub
    #[arg(long, value_parser = machine_id, allow_hyphen_values = true)]
    pub(crate) machine: String,
    /// DNS name or IP and port, e.g. spil.local:7420 or [::1]:7420
    #[arg(long, value_name = "HOST:PORT")]
    pub(crate) hub: Hub,
    /// Hub TLS certificate SHA-256, 64 lowercase hex digits
    #[arg(long, value_parser = fingerprint)]
    pub(crate) fingerprint: String,
    /// Override the platform data directory for credentials
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub(crate) struct Hub {
    pub(crate) address: String,
    pub(crate) name: ServerName<'static>,
}

impl FromStr for Hub {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let name = if let Ok(addr) = value.parse::<SocketAddr>() {
            ensure!(addr.port() != 0, "expected a nonzero port");
            ServerName::from(addr.ip())
        } else {
            let (host, port) = value.rsplit_once(':').context("expected HOST:PORT")?;
            ensure!(
                port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>()? != 0,
                "invalid port"
            );
            ServerName::DnsName(DnsName::try_from(host)?.to_owned())
        };
        Ok(Self {
            address: value.to_owned(),
            name,
        })
    }
}

fn fingerprint(value: &str) -> Result<String> {
    ensure!(
        value.len() == 64
            && value
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "expected 64 lowercase hex digits"
    );
    Ok(value.into())
}

pub(crate) fn pin() -> Result<SecretString> {
    eprintln!("Enter the six-digit pairing PIN:");
    let mut line = Vec::new();
    io::stdin().lock().take(9).read_until(b'\n', &mut line)?;
    let pin = line
        .strip_suffix(b"\r\n")
        .or_else(|| line.strip_suffix(b"\n"))
        .unwrap_or(&line);
    ensure!(
        pin.len() == 6 && pin.iter().all(u8::is_ascii_digit),
        "expected six ASCII digits"
    );
    Ok(SecretString::new(std::str::from_utf8(pin)?))
}

#[derive(Debug, Args)]
pub(crate) struct Run {
    /// Machine ID configured on the hub
    #[arg(long, value_parser = machine_id, allow_hyphen_values = true)]
    pub(crate) machine: String,
    /// Numeric loopback address and port
    #[arg(long, default_value = "127.0.0.1:7420", value_parser = loopback)]
    pub(crate) hub: SocketAddr,
    /// Use the stored hub, certificate and key for this machine
    #[arg(long, conflicts_with = "hub")]
    pub(crate) paired: bool,
    /// Connect to OBS WebSocket v5 on this PC. Password: SPIL_OBS_PASSWORD.
    #[arg(long,value_parser=obs_address,value_name="LOOPBACK:PORT")]
    pub(crate) obs: Option<SocketAddr>,
    /// Enable locally approved shell commands
    #[arg(long)]
    pub(crate) allow_shell: bool,
    /// Enable locally approved text and keystrokes
    #[arg(long)]
    pub(crate) allow_input: bool,
    /// Override the platform data directory for local approvals and credentials
    #[arg(long)]
    pub(crate) data_dir: Option<PathBuf>,
}

fn obs_address(value: &str) -> Result<SocketAddr> {
    let addr: SocketAddr = value.parse().context("expected IP:port")?;
    ensure!(
        addr.ip().is_loopback() && addr.port() != 0,
        "OBS requires a loopback address and nonzero port"
    );
    Ok(addr)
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
    fn obs_is_explicit_and_never_uses_a_remote_address() {
        let parse = |addr: &str| {
            Cli::try_parse_from(["spil-agent", "run", "--machine", "desktop", "--obs", addr])
        };
        assert!(parse("127.0.0.1:4455").is_ok());
        assert!(parse("[::1]:4455").is_ok());
        for addr in [
            "localhost:4455",
            "192.168.1.1:4455",
            "127.0.0.1:0",
            "0.0.0.0:4455",
        ] {
            assert!(parse(addr).is_err());
        }
    }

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
    fn discover_and_paired_run_do_not_require_a_hub_override() {
        assert!(Cli::try_parse_from(["spil-agent", "discover"]).is_ok());
        let args = ["spil-agent", "run", "--machine", "desk", "--paired"];
        assert!(Cli::try_parse_from(args).is_ok());
        assert!(Cli::try_parse_from(args.into_iter().chain(["--hub", "127.0.0.1:1"])).is_err());
    }

    #[test]
    fn pair_requires_an_explicit_authority_and_lowercase_fingerprint_but_no_pin_argument() {
        let parse = |hub: &str, fingerprint: &str, extra: &[&str]| {
            let args = [
                "spil-agent",
                "pair",
                "--machine",
                "desk",
                "--hub",
                hub,
                "--fingerprint",
                fingerprint,
            ];
            Cli::try_parse_from(args.iter().chain(extra))
        };
        let fp = "af09".repeat(16);
        for hub in ["spil.local:7420", "127.0.0.1:443", "[2001:db8::1]:7420"] {
            assert!(parse(hub, &fp, &["--data-dir", "local"]).is_ok(), "{hub}");
        }
        for hub in [
            "host",
            ":7420",
            "host:0",
            "a:65536",
            "a:1:2",
            "::1:7420",
            "ws://a:7420",
            "user@a:7420",
            "a/x:1",
            "a?b:2",
            "a#b:3",
            "a\\b:4",
            "a b:5",
        ] {
            assert!(parse(hub, &fp, &[]).is_err(), "{hub}");
        }
        for bad in [&fp[..63], &fp.to_uppercase(), &"g".repeat(64)] {
            assert!(parse("a:1", bad, &[]).is_err());
        }
        assert!(parse("a:1", &fp, &["--pin", "123456"]).is_err());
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
