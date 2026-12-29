mod fixture;
mod live;
#[cfg(test)]
mod live_tests;
mod render;
mod session;
#[cfg(test)]
mod tests;

use std::{fs::File, io::Read, path::PathBuf};

use anyhow::{Context, Result, ensure};
use spil_protocol::{ControlId, SecretString, SurfaceDecl};

#[derive(Debug, clap::Args)]
pub(crate) struct Surface {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Check a surface offline, or test a pinned hub using SPIL_SURFACE_TOKEN
    Test {
        #[arg(value_name = "manifest.json")]
        manifest: PathBuf,
        /// Native surface endpoint, e.g. spil.local:7420
        #[arg(long, requires = "fingerprint", value_name = "HOST:PORT", value_parser = live::authority)]
        // Clap propagates the global health URL by ID, including its value type.
        hub: Option<reqwest::Url>,
        /// Hub TLS leaf SHA-256, 64 lowercase hex digits
        #[arg(long, requires = "hub", value_name = "SHA256")]
        fingerprint: Option<String>,
    },
}

pub(crate) async fn run(surface: Surface) -> Result<()> {
    let Command::Test {
        manifest,
        hub,
        fingerprint,
    } = surface.command;
    let mut bytes = Vec::new();
    File::open(&manifest)
        .and_then(|file| file.take(1024 * 1024 + 1).read_to_end(&mut bytes))
        .with_context(|| format!("reading {}", manifest.display()))?;
    ensure!(bytes.len() <= 1024 * 1024, "surface manifest exceeds 1 MiB");
    let pad: SurfaceDecl = serde_json::from_slice(&bytes)
        .with_context(|| format!("invalid surface declaration in {}", manifest.display()))?;
    validate(&pad).with_context(|| format!("invalid manifest {}", manifest.display()))?;
    println!(
        "ok: {} ({}, {} controls, {:?})",
        pad.id,
        pad.kind,
        pad.controls.len(),
        pad.display
    );

    if let Some(pin) = fingerprint {
        let endpoint = hub.context("missing --hub HOST:PORT")?;
        ensure!(
            endpoint.scheme() == "wss",
            "expected --hub HOST:PORT after surface test"
        );
        let host = endpoint.host_str().context("missing hub hostname")?;
        let port = endpoint
            .port_or_known_default()
            .context("missing hub port")?;
        let hub = format!("{host}:{port}");
        let token = std::env::var("SPIL_SURFACE_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .context("set SPIL_SURFACE_TOKEN for the live surface test")?;
        live::check(&pad, &hub, &pin, SecretString::new(token)).await?;
        println!("ok: live {endpoint}");
    } else {
        fixture::check(&pad).await?;
        println!("ok: offline fixture, partial diff and sequence gap recovery");
    }
    println!("ok: handshake, layout, render.diff, unknown control, resync and reconnect");
    Ok(())
}

fn validate(pad: &SurfaceDecl) -> Result<()> {
    let valid =
        |id: &str| !id.trim().is_empty() && id.len() <= 128 && !id.chars().any(char::is_control);
    ensure!(
        valid(pad.id.as_str()),
        "expected a nonblank surface id of at most 128 bytes"
    );
    ensure!(
        valid(&pad.kind),
        "expected a nonblank kind of at most 128 bytes"
    );
    ensure!(
        (1..=512).contains(&pad.controls.len()),
        "expected 1 to 512 controls"
    );
    for (index, key) in pad.controls.iter().enumerate() {
        ensure!(
            valid(key.id.as_str()),
            "controls[{index}].id must be nonblank and at most 128 bytes"
        );
    }
    pad.validate()?;
    Ok(())
}

fn unknown(pad: &SurfaceDecl) -> ControlId {
    let mut n = 0;
    loop {
        let id = ControlId::new(format!("probe-{n}"));
        if !pad.controls.iter().any(|key| key.id == id) {
            return id;
        }
        n += 1;
    }
}
