mod assets;
mod cli;
mod config;
mod hub;
mod surface;
mod templates;

use anyhow::Result;
use clap::Parser;

use cli::{Cli, Command};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Templates(args) => templates::run(args, &cli.config_dir, &cli.security_dir)?,
        Command::Surface(command) => surface::run(command).await?,
        Command::Config(command) => config::run(command, &cli.config_dir, &cli.security_dir)?,
        Command::Assets(command) => {
            assets::run(command, &cli.config_dir, &cli.security_dir).await?
        }
        Command::Audit { limit } => {
            assets::audit(&cli.config_dir, &cli.security_dir, limit).await?
        }
        Command::Version => println!("spil {}", env!("CARGO_PKG_VERSION")),
        Command::Health => {
            let mut client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
            if let Some(path) = cli.ca_cert {
                anyhow::ensure!(
                    cli.hub.scheme() == "https",
                    "--ca-cert requires an HTTPS hub"
                );
                let cert = reqwest::Certificate::from_der(&std::fs::read(path)?)?;
                client = client.tls_certs_only([cert]);
            }
            let health = hub::fetch_health(&client.build()?, &cli.hub).await?;
            println!(
                "hub {}: {} (version {})",
                cli.hub, health.status, health.version
            );
        }
    }
    Ok(())
}
