use std::path::Path;

use anyhow::{Context, Error, Result, ensure};
use clap::Subcommand;
use spil_config::{ConfigApply, Workspace};

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Check local configuration and references without writing or fetching
    Validate,
    /// Print the local changes, asset checks, base and review token as JSON
    Plan,
    /// Commit the local configuration reviewed with `spil plan`
    Apply {
        /// Base revision from the reviewed plan
        #[arg(long)]
        base: String,
        /// Token from that same plan
        #[arg(long)]
        token: String,
        /// One-line Git commit message describing the change
        #[arg(long, value_parser = commit_message)]
        message: String,
    },
    /// Restore the preceding configuration in a new commit
    Undo {
        /// Current revision to undo, as printed by `spil revision`
        #[arg(long)]
        base: String,
    },
    /// Print the current local configuration revision, or `initial` before the first commit
    Revision,
}

fn commit_message(value: &str) -> Result<String, String> {
    let message = value.trim();
    if message.contains(char::is_control) || !message.chars().any(char::is_alphanumeric) {
        return Err("describe the change in one line".into());
    }
    Ok(message.into())
}

pub(crate) fn run(command: Command, root: &Path, private: &Path) -> Result<()> {
    let open = || Workspace::open(root, private);
    match command {
        Command::Validate => {
            // The file diagnostics already include the parser's full message.
            let files = spil_config_files::read(root)
                .map_err(Error::msg)
                .with_context(|| format!("could not read {}", root.display()))?;
            spil_config_files::parse(&files).map_err(Error::msg)?;
            println!(
                "Configuration valid: {} (managed files: {})",
                root.display(),
                files.len()
            );
        }
        Command::Plan => {
            let ws = open()?;
            let draft = ws.draft().map_err(Error::msg)?;
            let plan = ws.plan(&draft)?;
            println!("{}", serde_json::to_string_pretty(&plan)?);
            ensure!(
                plan.errors.is_empty(),
                "resolve plan errors before applying"
            );
        }
        Command::Apply {
            base,
            token,
            message,
        } => {
            let mut ws = open()?;
            let apply = ConfigApply {
                base,
                token,
                message,
                config: ws.draft().map_err(Error::msg)?.config,
            };
            println!("{}", ws.apply(&apply, "cli")?);
        }
        Command::Undo { base } => println!("{}", open()?.undo(&base, "cli")?),
        Command::Revision => println!("{}", open()?.revision()),
    }
    Ok(())
}
