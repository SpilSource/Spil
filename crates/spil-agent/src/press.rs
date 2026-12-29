use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
use clap::Args;
use reqwest::{Client, StatusCode, redirect, retry};
use serde_json::json;
use spil_model::id::{ButtonId, ProfileId};

use crate::{cli::Hub, credentials::Credentials};

#[derive(Debug, Args)]
pub(crate) struct Press {
    /// Saved profile ID
    #[arg(long)]
    profile: ProfileId,
    /// Saved button ID
    #[arg(long)]
    button: ButtonId,
    /// Select a machine if several are paired
    #[arg(long, allow_hyphen_values = true)]
    machine: Option<String>,
    /// Override the platform data directory used during pairing
    #[arg(long)]
    data_dir: Option<PathBuf>,
}

// Only resolve paths: starting the desktop platform probes tools and installs a tray.
#[cfg(any(target_os = "linux", windows))]
fn default_dir() -> Result<PathBuf> {
    use spil_platform::Paths;
    #[cfg(target_os = "linux")]
    use spil_platform_linux::LinuxPaths as HostPaths;
    #[cfg(windows)]
    use spil_platform_windows::WindowsPaths as HostPaths;

    Ok(HostPaths::from_env().data_dir()?)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn default_dir() -> Result<PathBuf> {
    anyhow::bail!("specify --data-dir on this platform")
}

fn load(dir: &Path, requested: Option<&str>) -> Result<Credentials> {
    // Match directory entries rather than treating a CLI value as part of a path.
    let suffix = if cfg!(windows) { ".dpapi" } else { ".json" };
    let mut selected = None;
    for entry in std::fs::read_dir(dir.join("credentials")).context("run spil-agent pair first")? {
        let name = entry?.file_name();
        let Some(machine) = name
            .to_str()
            .and_then(|s| s.strip_prefix("agent-"))
            .and_then(|s| s.strip_suffix(suffix))
        else {
            continue;
        };
        if requested.is_some_and(|id| id != machine) {
            continue;
        }
        ensure!(
            selected.is_none(),
            "multiple paired machines; specify --machine"
        );
        selected = Some(machine.to_owned());
    }
    let machine =
        selected.context("no matching paired machine; check --data-dir or run spil-agent pair")?;
    Credentials::load(dir, &machine).context("could not load agent credentials")
}

pub(crate) async fn run(args: Press) -> Result<()> {
    let dir = match args.data_dir {
        Some(dir) => dir,
        None => default_dir()?,
    };
    let credentials = load(&dir, args.machine.as_deref())?;
    let hub: Hub = credentials.hub.parse()?;
    let config = spil_pki::client_config(
        &credentials.fingerprint,
        Some((&credentials.cert, &credentials.key)),
    )?;
    let client = Client::builder()
        .tls_backend_preconfigured(config)
        .https_only(true)
        .no_proxy()
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build()?;
    let response = client
        .post(format!("https://{}/api/agent/press", hub.address))
        .json(&json!({"profile": args.profile, "button": args.button}))
        .send()
        .await
        .map_err(|_| anyhow!("could not confirm press; check the hub and pairing"))?;
    let status = response.status();
    ensure!(
        status == StatusCode::NO_CONTENT,
        "press failed: HTTP {status}"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
