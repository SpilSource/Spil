mod capabilities;
mod cli;
mod client;
mod host;

use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use spil_agent_core::Agent;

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
        Command::Run(args) => {
            let token = cli::token()?;
            let platform = host::platform();
            let data_dir = match args.data_dir {
                Some(dir) => dir,
                None => platform.paths().data_dir()?,
            };
            let agent = Agent::new(
                platform,
                host::NAME,
                data_dir,
                args.allow_shell,
                args.allow_input,
            )?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let result = runtime.block_on(client::run(agent, args.hub, args.machine, token));
            // Give the core's 20 s shell timeout a chance to reap an in-flight child.
            runtime.shutdown_timeout(Duration::from_secs(25));
            result?;
        }
    }
    Ok(())
}
