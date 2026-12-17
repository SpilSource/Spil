mod cli;
mod hub;

use anyhow::Result;
use clap::Parser;

use cli::{Cli, Command};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Version => println!("spil {}", env!("CARGO_PKG_VERSION")),
        Command::Health => {
            let health = hub::fetch_health(&reqwest::Client::new(), &cli.hub).await?;
            println!(
                "hub {}: {} (version {})",
                cli.hub, health.status, health.version
            );
        }
    }
    Ok(())
}
