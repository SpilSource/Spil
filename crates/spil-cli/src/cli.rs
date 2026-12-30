use clap::{Parser, Subcommand};
use reqwest::Url;

#[derive(Debug, Parser)]
#[command(name = "spil", version, about = "Spil command-line tool")]
pub(crate) struct Cli {
    /// Base URL of the hub
    #[arg(
        long,
        global = true,
        env = "SPIL_HUB",
        default_value = "http://127.0.0.1:7420"
    )]
    pub(crate) hub: Url,
    /// Trust only this verified Spil CA (DER) for HTTPS
    #[arg(long, global = true, env = "SPIL_CA_CERT")]
    pub(crate) ca_cert: Option<std::path::PathBuf>,
    /// Local hub configuration repository
    #[arg(long, global = true, default_value = "spil.d")]
    pub(crate) config_dir: std::path::PathBuf,
    /// Local hub private settings and audit database, outside the config repository
    #[arg(long, global = true, default_value = "spil.private")]
    pub(crate) security_dir: std::path::PathBuf,

    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Inspect, review, install or export Git templates
    Templates(crate::templates::Templates),
    /// Validate and exercise a surface manifest
    Surface(crate::surface::Surface),
    /// Check that the hub is reachable and healthy
    Health,
    /// Print the CLI version
    Version,
    #[command(flatten)]
    Config(crate::config::Command),
    /// Administer assets locally on the hub machine
    #[command(subcommand)]
    Assets(crate::assets::Command),
    /// Show local asset audit records, newest first (one JSON object per line)
    Audit {
        #[arg(long, default_value_t = 100)]
        limit: u32,
    },
}

#[cfg(test)]
mod tests {
    use std::{env, ffi::OsStr, process, thread};

    use clap::Parser;

    use super::*;

    fn with_hub(value: Option<&str>, check: impl FnOnce()) {
        if env::var_os("SPIL_HUB").as_deref() == value.map(OsStr::new) {
            return check();
        }

        // Rerun just this test without changing the environment of parallel tests.
        let mut child = process::Command::new(env::current_exe().unwrap());
        child.args(["--exact", thread::current().name().unwrap()]);
        child.env_remove("SPIL_HUB");
        if let Some(value) = value {
            child.env("SPIL_HUB", value);
        }
        let output = child.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
    }

    #[test]
    fn hub_defaults_to_the_local_hub_bind() {
        with_hub(None, || {
            let cli = Cli::try_parse_from(["spil", "health"]).unwrap();
            assert_eq!(cli.hub.as_str(), "http://127.0.0.1:7420/");
            assert!(matches!(cli.command, Command::Health));
        });
    }

    #[test]
    fn spil_hub_overrides_default() {
        with_hub(Some("https://env.example:9000"), || {
            let cli = Cli::try_parse_from(["spil", "health"]).unwrap();
            assert_eq!(cli.hub.as_str(), "https://env.example:9000/");
        });
    }

    #[test]
    fn hub_flag_overrides_spil_hub_before_and_after_the_subcommand() {
        with_hub(Some("https://env.example:9000"), || {
            for args in [
                ["spil", "--hub", "http://hub.lan:8000", "health"],
                ["spil", "health", "--hub", "http://hub.lan:8000"],
            ] {
                let cli = Cli::try_parse_from(args).unwrap();
                assert_eq!(cli.hub.as_str(), "http://hub.lan:8000/");
            }
        });
    }

    #[test]
    fn version_subcommand_parses() {
        with_hub(None, || {
            let cli = Cli::try_parse_from(["spil", "version"]).unwrap();
            assert!(matches!(cli.command, Command::Version));
        });
    }

    #[test]
    fn private_root_is_an_explicit_cli_option() {
        assert!(
            Cli::try_parse_from([
                "spil",
                "health",
                "--hub",
                "https://spil.local:7420",
                "--ca-cert",
                "spil-ca.cer"
            ])
            .is_ok()
        );
    }

    #[test]
    fn invalid_hub_url_is_rejected() {
        assert!(Cli::try_parse_from(["spil", "--hub", "not a url", "health"]).is_err());
    }
}
