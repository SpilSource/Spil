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

    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Check that the hub is reachable and healthy
    Health,
    /// Print the CLI version
    Version,
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn hub_defaults_to_the_local_hub_bind() {
        let cli = Cli::try_parse_from(["spil", "health"]).unwrap();
        assert_eq!(cli.hub.as_str(), "http://127.0.0.1:7420/");
        assert!(matches!(cli.command, Command::Health));
    }

    #[test]
    fn hub_flag_works_after_the_subcommand() {
        let cli = Cli::try_parse_from(["spil", "health", "--hub", "http://hub.lan:8000"]).unwrap();
        assert_eq!(cli.hub.as_str(), "http://hub.lan:8000/");
    }

    #[test]
    fn version_subcommand_parses() {
        let cli = Cli::try_parse_from(["spil", "version"]).unwrap();
        assert!(matches!(cli.command, Command::Version));
    }

    #[test]
    fn invalid_hub_url_is_rejected() {
        assert!(Cli::try_parse_from(["spil", "--hub", "not a url", "health"]).is_err());
    }
}
