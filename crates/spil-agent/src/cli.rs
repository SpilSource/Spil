use clap::{Parser, Subcommand};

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
}
