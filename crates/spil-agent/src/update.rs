//! Only a paired connection may deliver an update. Independently of hub policy,
//! accept only a newer signed agent build for this exact OS and architecture.
mod swap;
#[cfg(test)]
mod tests;

use crate::client::Assets;
use anyhow::{Result, ensure};
use spil_agent_core::Agent;
use spil_update::{Kind, SignedRelease, UpdateOffer, UpdatePolicy};
use std::{path::Path, time::Duration};

pub(crate) struct Verified {
    bytes: Vec<u8>,
    release: SignedRelease,
}

impl Verified {
    pub(crate) fn install(self) -> Result<()> {
        let args = std::env::args_os().skip(1).collect::<Vec<_>>();
        swap::install(&self.bytes, &self.release.version, &args)
    }
}

fn target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Debug, PartialEq)]
enum Decision {
    Skip,
    Notify,
    Install,
}

fn decision(
    r: &SignedRelease,
    version: &str,
    policy: UpdatePolicy,
    approved: bool,
    attempted: Option<&str>,
) -> Decision {
    if r.target != target()
        || r.kind != Kind::Agent
        || !r.newer_than(version).unwrap_or(false)
        || attempted == Some(r.sha256.as_str())
        || r.size > 128 * 1024 * 1024
        || r.size == 0
    {
        return Decision::Skip;
    }
    if policy == UpdatePolicy::Auto || approved {
        Decision::Install
    } else if policy == UpdatePolicy::Notify {
        Decision::Notify
    } else {
        Decision::Skip
    }
}

fn ready(path: &Path) -> std::io::Result<()> {
    std::fs::File::create_new(path).map(drop)
}

pub(crate) fn welcome() {
    if let Some(path) = std::env::var_os("SPIL_UPDATE_HEALTH") {
        let _ = ready(Path::new(&path));
    }
}

async fn download(request: reqwest::RequestBuilder, max: usize) -> Result<Vec<u8>> {
    let mut response = request.timeout(Duration::from_secs(120)).send().await?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "mirror unavailable"
    );
    ensure!(
        response
            .content_length()
            .is_none_or(|len| len <= max as u64),
        "update too large"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(chunk.len() <= max - bytes.len(), "update too large");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn check(
    client: &Assets,
    key: &str,
    agent: &Agent,
    notified: &mut Option<String>,
) -> Result<Option<Verified>> {
    let path = format!("/api/agent/update?target={}", target());
    let offer: UpdateOffer = serde_json::from_slice(&download(client.get(&path), 8192).await?)?;
    let Some(release) = offer.release else {
        return Ok(None);
    };
    release.verify_metadata(key)?;
    let attempted = std::fs::read_to_string(&client.attempt).ok();
    match decision(
        &release,
        env!("CARGO_PKG_VERSION"),
        offer.policy,
        offer.approved,
        attempted.as_deref(),
    ) {
        Decision::Skip => return Ok(None),
        Decision::Notify => {
            if notified.as_ref() != Some(&release.sha256) {
                let agent = agent.clone();
                let version = release.version;
                tokio::task::spawn_blocking(move || agent.update_available(&version)).await?;
                *notified = Some(release.sha256);
            }
            return Ok(None);
        }
        Decision::Install => {}
    }
    let path = format!(
        "/api/agent/update/download?target={}&sha256={}",
        target(),
        release.sha256
    );
    let bytes = download(client.get(&path), release.size as usize).await?;
    let verified = tokio::task::spawn_blocking(move || -> Result<_> {
        release.verify(spil_update::public_key()?, &bytes)?;
        Ok(Verified { bytes, release })
    })
    .await??;
    // A client that rolls back must not repeatedly restart into the failed build.
    let mut marker = tempfile::NamedTempFile::new_in(
        client
            .attempt
            .parent()
            .ok_or_else(|| anyhow::anyhow!("no cache directory"))?,
    )?;
    std::io::Write::write_all(&mut marker, verified.release.sha256.as_bytes())?;
    marker.as_file().sync_all()?;
    marker.persist(&client.attempt)?;
    Ok(Some(verified))
}

pub(crate) async fn monitor(client: Option<&Assets>, agent: &Agent) -> Verified {
    let (Some(client), Ok(key)) = (client, spil_update::public_key()) else {
        return std::future::pending().await;
    };
    let mut notified = None;
    tokio::time::sleep(Duration::from_secs(15)).await;
    loop {
        match check(client, key, agent, &mut notified).await {
            Ok(Some(verified)) => return verified,
            Ok(None) => {}
            Err(_) => eprintln!("Signed update check failed; keeping running version"),
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}
