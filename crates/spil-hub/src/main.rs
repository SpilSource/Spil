mod args;

use std::sync::Arc;

use anyhow::{Context, Result};
use clap::Parser;
use spil_hub::{AppState, HubSecurity, PcBindings};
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
    if args.origin.is_none() && !args.bind.ip().is_loopback() {
        anyhow::bail!("set --origin to enable authenticated LAN access");
    }
    if args.origin.is_some() {
        // Check before creating any files a config commit could pick up.
        spil_hub::check_directories(&args.config_dir, &args.security_dir)?;
        let root = args.config_dir.canonicalize()?;
        if let Some(key) = &args.tls_key
            && key.canonicalize()?.starts_with(&root)
        {
            anyhow::bail!("keep the TLS key outside the configuration repository");
        }
    }
    let mut state = AppState::open(&args.database)
        .await
        .with_context(|| format!("opening hub database {}", args.database.display()))?;
    let security = if let Some(origin) = &args.origin {
        let password = std::env::var("SPIL_ADMIN_PASSWORD")
            .ok()
            .map(SecretString::new);
        let external = args.tls_cert.as_deref().zip(args.tls_key.as_deref());
        let s = Arc::new(
            HubSecurity::open(
                &args.security_dir,
                origin,
                args.allow_http,
                external,
                password,
            )
            .await?,
        );
        state = state
            .with_security(s.clone())
            .with_assets(&args.config_dir)?
            .with_config(&args.config_dir, &args.security_dir)?;
        state.start_asset_scrub();
        Some(s)
    } else {
        None
    };
    if !args.pc_members.is_empty() {
        let bindings = match args.pc_actions {
            Some(path) => PcBindings::parse(&std::fs::read(path)?)?,
            None => PcBindings::default(),
        };
        state = if security.is_some() {
            state.with_paired_pc(args.pc_members, bindings)?
        } else {
            let token = std::env::var("SPIL_AGENT_TOKEN")
                .context("set SPIL_AGENT_TOKEN to enable the local PC deck")?;
            state.with_pc(args.pc_members, SecretString::new(token), bindings)?
        };
    }
    let listener = TcpListener::bind(args.bind)
        .await
        .with_context(|| format!("failed to bind {}", args.bind))?;
    let addr = listener.local_addr()?;
    if let Some(s) = security.filter(|_| !args.allow_http) {
        let _discovery = if args.no_discovery || addr.ip().is_loopback() {
            None
        } else {
            spil_discovery::advertise(
                addr,
                state.hub_id(),
                env!("CARGO_PKG_VERSION"),
                s.fingerprint(),
            )
            .map_err(|error| tracing::warn!(%error,"mDNS unavailable"))
            .ok()
        };
        tracing::info!(%addr,fingerprint=s.fingerprint(),ca_sha256=s.ca_fingerprint(),"spil-hub listening with TLS");
        s.serve(listener, spil_hub::app(state), shutdown_signal())
            .await?;
    } else {
        if args.allow_http {
            tracing::warn!("HTTP exposes credentials and deck traffic to the network");
        }
        tracing::info!(%addr, "spil-hub listening");
        axum::serve(listener, spil_hub::app(state))
            .with_graceful_shutdown(shutdown_signal())
            .await
            .context("server error")?;
    }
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
