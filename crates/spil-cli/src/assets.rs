mod files;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use spil_assets::Store;
use spil_fetch::Fetcher;
use spil_model::asset::{AssetKind, AssetRef, AssetSourceKey, AssetUrl};
use spil_resolve::{Audit, Error, Mode, Outcome, Report, Request, ResolvedAsset};

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Validate and copy a local file into assets/, then vendor and lock it
    Add {
        file: PathBuf,
        /// Defaults to sound for audio extensions, icon otherwise
        #[arg(long, value_parser = kind)]
        kind: Option<AssetKind>,
    },
    /// Resolve button assets or one specific path, URL or hash
    Resolve {
        source: Option<String>,
        #[arg(long, requires = "source", value_parser = kind)]
        kind: Option<AssetKind>,
        /// Inspect local changes and required hosts without writing or fetching
        #[arg(long, conflicts_with = "network")]
        plan: bool,
        /// Allow downloads under the hub's private host policy
        #[arg(long)]
        network: bool,
    },
    /// Check a locked URL for changes; pass --apply to publish
    Refresh {
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        url: Option<AssetUrl>,
        /// Include every URL in the lock
        #[arg(long)]
        all: bool,
        /// Allow downloads under the hub's private host policy
        #[arg(long)]
        network: bool,
        /// Publish the new lock only if every refresh succeeds
        #[arg(long)]
        apply: bool,
    },
    /// List unreferenced blobs. Stop the hub before deleting
    Gc {
        /// Delete candidates instead of a dry run
        #[arg(long)]
        delete: bool,
    },
    /// Verify stored hashes and report corruption without removing anything
    Scrub,
}

fn kind(value: &str) -> Result<AssetKind, String> {
    serde_json::from_value(value.into()).map_err(|e| e.to_string())
}

fn default_kind(name: &str) -> AssetKind {
    match name.split('?').next().and_then(|s| s.rsplit_once('.')) {
        Some((_, "wav" | "ogg" | "mp3" | "flac")) => AssetKind::Sound,
        _ => AssetKind::Icon,
    }
}

pub(crate) async fn audit(root: &Path, private: &Path, limit: u32) -> Result<()> {
    let mut audit = open_audit(root, private).await?;
    for record in audit.recent(limit).await? {
        println!("{}", serde_json::to_string(&record)?);
    }
    Ok(())
}

async fn open_audit(root: &Path, private: &Path) -> Result<Audit> {
    files::private_dir(root, private)?;
    let db = private.join("assets-audit.db");
    if let Ok(meta) = db.symlink_metadata() {
        ensure!(meta.is_file(), "expected regular audit database");
    }
    Ok(Audit::open(&db).await?)
}

pub(crate) async fn run(command: Command, root: &Path, private: &Path) -> Result<()> {
    let store = Store::open(root)?;
    let _writer = match &command {
        Command::Add { .. }
        | Command::Resolve { plan: false, .. }
        | Command::Refresh { apply: true, .. }
        | Command::Gc { delete: true } => Some(spil_config::acquire(root)?),
        _ => None,
    };
    let (requests, mode, network) = match command {
        Command::Scrub => {
            let bad = store.scrub()?;
            for hash in &bad {
                println!("corrupt {hash}");
            }
            println!("{} corrupt blobs", bad.len());
            ensure!(bad.is_empty(), "asset scrub found corruption");
            return Ok(());
        }
        Command::Gc { delete } => {
            let keep = files::roots(root, &store)?;
            let candidates = store.gc(&keep, delete)?;
            let action = if delete {
                "deleted"
            } else {
                "dry run: would delete"
            };
            for hash in &candidates {
                println!("{action} {hash}");
            }
            println!("{action} {} blobs", candidates.len());
            if !delete {
                println!("Stop the hub before running gc --delete.");
            }
            return Ok(());
        }
        Command::Add { file, kind } => {
            let mut requests = files::buttons(root)?;
            let source = files::add(root, &file, kind)?;
            requests.retain(|r| r.source.source_key() == source.source.source_key());
            requests.push(source);
            (requests, Mode::Apply, false)
        }
        Command::Resolve {
            source,
            kind,
            plan,
            network,
        } => {
            let mut requests = files::buttons(root)?;
            if let Some(text) = source {
                let source: AssetRef = serde_json::from_value(text.clone().into())?;
                requests.retain(|r| match &source {
                    AssetRef::Hash { .. } => r.source == source,
                    _ => r.source.source_key() == source.source_key(),
                });
                if requests.is_empty() || kind.is_some() {
                    requests.push(Request {
                        source,
                        kind: kind.unwrap_or_else(|| default_kind(&text)),
                    });
                }
            }
            (
                requests,
                if plan { Mode::Plan } else { Mode::Apply },
                network,
            )
        }
        Command::Refresh {
            url,
            apply,
            network,
            ..
        } => {
            let lock = store.load_lock()?;
            let mut requests = files::buttons(root)?;
            requests.retain(|r| {
                matches!(&r.source, AssetRef::Url {url: candidate,..}
                if url.as_ref().is_none_or(|u| u == candidate)
                && lock.entries.contains_key(&AssetSourceKey::Url(candidate.clone())))
            });
            for (key, entry) in lock.entries {
                if let AssetSourceKey::Url(candidate) = key
                    && url.as_ref().is_none_or(|u| u == &candidate)
                    && !requests
                        .iter()
                        .any(|r| matches!(&r.source, AssetRef::Url{url,..} if url == &candidate))
                {
                    let kind = if AssetKind::Sound.accepts(entry.media_type) {
                        AssetKind::Sound
                    } else {
                        AssetKind::Icon
                    };
                    requests.push(Request {
                        source: AssetRef::Url {
                            url: candidate,
                            sha256: None,
                        },
                        kind,
                    });
                }
            }
            ensure!(
                !requests.is_empty(),
                "no matching locked URL; run assets resolve first"
            );
            (
                requests,
                if apply {
                    Mode::Refresh
                } else {
                    Mode::CheckRefresh
                },
                network,
            )
        }
    };
    if requests.is_empty() {
        println!("No button assets found. Specify a source or add a button in buttons/.");
        return Ok(());
    }
    let result = if mode == Mode::Plan {
        spil_resolve::plan(&store, &requests).await
    } else {
        let mut audit = open_audit(root, private).await?;
        let fetcher = if network {
            let policy = files::policy(private).context("invalid private assets-fetch.json")?;
            Some(Fetcher::new(policy)?)
        } else {
            None
        };
        spil_resolve::resolve(
            &store,
            &requests,
            mode,
            fetcher.as_ref(),
            &mut audit,
            "local-admin",
        )
        .await
    };
    match &result {
        Ok(reports) | Err(Error::Rejected(reports)) => reports.iter().for_each(print_report),
        _ => {}
    }
    result?;
    Ok(())
}

fn describe(asset: ResolvedAsset) -> String {
    format!(
        "{} ({} bytes, {:?})",
        asset.hash, asset.size, asset.media_type
    )
}

fn print_report(report: &Report) {
    let label = match report.outcome {
        Outcome::NeedsResolve => "needs resolve",
        Outcome::Unchanged => "unchanged",
        Outcome::Resolved => "resolved",
        Outcome::Changed => "changed",
        Outcome::Failed => "failed",
        Outcome::Stale => "stale",
        Outcome::Fetching => "fetching",
    };
    print!("{label}: {} [{:?}]", report.source, report.kind);
    if let Some(host) = &report.host {
        print!(" host={host}");
    }
    if let Some(old) = report.before
        && report.after != report.before
    {
        print!(" {}", describe(old));
    }
    if let Some(asset) = report.after {
        print!(" -> {}", describe(asset));
    }
    if let Some(reason) = &report.reason {
        print!(": {reason}");
    }
    println!();
}
