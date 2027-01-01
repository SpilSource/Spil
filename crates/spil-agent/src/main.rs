mod capabilities;
mod cli;
mod client;
mod credentials;
mod host;
mod press;
mod shortcuts;
mod update;

use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use spil_agent_core::Agent;

use cli::{Cli, Command};
use client::Connection;
use credentials::Credentials;

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Press(args) => runtime()?.block_on(press::run(args))?,
        Command::Shortcuts(args) => shortcuts::run(args)?,
        Command::Capabilities { json } => {
            let report =
                capabilities::CapabilityReport::new(host::NAME, &host::platform().capabilities());
            if json {
                println!("{}", report.to_json()?);
            } else {
                print!("{}", report.to_human());
            }
        }
        Command::Discover => {
            let hubs = spil_discovery::browse(Duration::from_secs(3))?;
            if hubs.is_empty() {
                eprintln!("No Spil hubs found.");
            } else {
                eprintln!("Verify the fingerprint on the hub before pairing.");
            }
            for hub in hubs {
                for address in hub.addresses {
                    println!(
                        "{} {} {address} {}",
                        hub.hub_id, hub.version, hub.fingerprint
                    );
                }
            }
        }
        Command::Pair(mut args) => {
            let data_dir = match args.data_dir.take() {
                Some(dir) => dir,
                None => host::platform().paths().data_dir()?,
            };
            let pin = cli::pin()?;
            let credentials = runtime()?.block_on(client::pair(&args, pin))?;
            credentials
                .save(&data_dir)
                .context("could not save agent credentials")?;
            println!("Paired {} with {}", args.machine, args.hub.address);
        }
        Command::Run(args) => {
            let token = (!args.paired).then(cli::token).transpose()?;
            let platform = host::platform();
            let cache_dir = args.data_dir.as_ref().map(|dir| dir.join("cache"));
            let data_dir = match args.data_dir {
                Some(dir) => dir,
                None => platform.paths().data_dir()?,
            };
            let hub = match token {
                Some(token) => Connection::Local(args.hub, token),
                None => {
                    let credentials = Credentials::load(&data_dir, &args.machine)
                        .context("could not load agent credentials; run spil-agent pair")?;
                    let cache_dir = match cache_dir {
                        Some(dir) => dir,
                        None => platform.paths().cache_dir()?,
                    };
                    Connection::paired(credentials, &cache_dir)
                        .context("could not initialize paired agent")?
                }
            };
            let agent = Agent::new(
                platform,
                host::NAME,
                data_dir,
                args.allow_shell,
                args.allow_input,
            )?;
            let runtime = runtime()?;
            let result = runtime.block_on(client::run(agent, hub, args.machine, args.obs));
            // Give the core's 20 s shell timeout a chance to reap an in-flight child.
            runtime.shutdown_timeout(Duration::from_secs(25));
            if let Some(update) = result? {
                update.install()?;
            }
        }
    }
    Ok(())
}
