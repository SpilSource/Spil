mod capabilities;
mod cli;
mod host;

use anyhow::Result;
use clap::Parser;

use cli::{Cli, Command};

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Capabilities { json } => {
            let report =
                capabilities::CapabilityReport::new(host::NAME, &host::platform().capabilities());
            if json {
                println!("{}", report.to_json()?);
            } else {
                print!("{}", report.to_human());
            }
        }
    }
    Ok(())
}
