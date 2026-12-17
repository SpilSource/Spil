mod args;

use anyhow::{Context, Result};
use clap::Parser;
use spil_hub::{AppState, PcBindings};
use spil_protocol::SecretString;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use args::Args;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    if !args.pc_members.is_empty() && !args.bind.ip().is_loopback() {
        anyhow::bail!("--pc-members requires a loopback listener until pairing is configured");
    }
    let mut state = AppState::open(&args.database)
        .await
        .with_context(|| format!("opening hub database {}", args.database.display()))?;
    if !args.pc_members.is_empty() {
        let token = std::env::var("SPIL_AGENT_TOKEN")
            .context("set SPIL_AGENT_TOKEN to enable the PC deck")?;
        let bindings = match args.pc_actions {
            Some(path) => PcBindings::parse(&std::fs::read(path)?)?,
            None => PcBindings::default(),
        };
        state = state.with_pc(args.pc_members, SecretString::new(token), bindings)?;
    }
    let listener = TcpListener::bind(args.bind)
        .await
        .with_context(|| format!("failed to bind {}", args.bind))?;
    tracing::info!(addr = %listener.local_addr()?, "spil-hub listening");

    axum::serve(listener, spil_hub::app(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")?;
    tracing::info!("spil-hub stopped");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "failed to listen for ctrl-c");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}
