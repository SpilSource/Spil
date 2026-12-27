use std::path::Path;

use spil_assets::Store;
use spil_config_files::Files;
use spil_model::{
    asset::{AssetKind, AssetLockFile, AssetRef},
    button::{ActionStep, Icon, Invoke},
    config::Config,
};
use spil_resolve::{Audit, Mode, Report, Request};

use crate::{Error, disk};

fn requests(config: &Config) -> Result<Vec<Request>, Error> {
    let mut requests = vec![];
    for button in config.buttons.values() {
        requests.extend(Request::for_button(button)?);
    }
    for profile in config.profiles.values() {
        for (_, icon) in profile.overrides.icons() {
            if let Icon::Asset(source) = icon {
                requests.push(Request {
                    source: source.clone(),
                    kind: AssetKind::Icon,
                });
            }
        }
        for (_, call) in profile.overrides.invocations() {
            if call.action == "audio.play"
                && let Some(sound) = call.params.get("sound")
            {
                requests.push(Request {
                    source: serde_json::from_value(sound.clone())?,
                    kind: AssetKind::Sound,
                });
            }
        }
    }
    Ok(requests)
}

// The synchronous file engine also runs from the async CLI. Isolate its
// short-lived runtime so no caller has to nest a Tokio block_on.
fn run<T: Send>(work: impl Future<Output = Result<T, Error>> + Send) -> Result<T, Error> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(work)
            })
            .join()
            .map_err(|_| Error::Invalid("asset worker failed".into()))?
    })
}

fn summary(reports: &[Report]) -> Vec<String> {
    reports
        .iter()
        .map(|r| {
            let hash = |asset: Option<spil_resolve::ResolvedAsset>| {
                asset.map_or_else(|| "unresolved".into(), |a| a.hash.to_string())
            };
            format!("{}: {} → {}", r.source, hash(r.before), hash(r.after))
        })
        .collect()
}

pub(super) fn preview(
    store: &Store,
    config: &Config,
    errors: &mut Vec<String>,
) -> Result<Vec<String>, Error> {
    if store.load_lock().is_err() {
        errors.push("assets.lock.yaml: cannot read the asset lock".into());
        return Ok(vec![]);
    }
    for (id, call) in config.invocations() {
        if call.action == "audio.play" && !call.params.contains_key("sound") {
            errors.push(format!("buttons/{id}: audio.play requires a sound"));
        }
    }
    let refs = requests(config)?;
    if refs.is_empty() {
        return Ok(vec![]);
    }
    let reports = run(async {
        match spil_resolve::plan(store, &refs).await {
            Ok(reports) | Err(spil_resolve::Error::Rejected(reports)) => Ok(reports),
            Err(error) => Err(error.into()),
        }
    })?;
    for report in &reports {
        if let Some(reason) = &report.reason {
            errors.push(format!("{}: {reason}", report.source));
        } else if report.after.is_none() {
            errors.push(format!(
                "{}: resolve in Asset sources before applying",
                report.source
            ));
        }
    }
    Ok(summary(&reports))
}

pub(super) fn apply(
    store: &Store,
    config: &Config,
    private: &Path,
    actor: &str,
    expected: &[String],
) -> Result<(), Error> {
    let refs = requests(config)?;
    if refs.is_empty() {
        return Ok(());
    }
    run(async {
        let mut audit = Audit::open(&private.join("assets-audit.db")).await?;
        let reports =
            spil_resolve::resolve(store, &refs, Mode::Apply, None, &mut audit, actor).await?;
        if summary(&reports) != expected {
            return Err(Error::Conflict);
        }
        Ok(())
    })
}

fn lock(files: &Files) -> Result<Option<AssetLockFile>, Error> {
    Ok(if let Some(bytes) = files.get(disk::LOCK) {
        let options =
            serde_saphyr::options! {budget:serde_saphyr::budget!{max_documents:1,max_aliases:0}};
        Some(
            serde_saphyr::from_slice_with_options::<AssetLockFile>(bytes, options)
                .map_err(|_| Error::Invalid("invalid historical asset lock".into()))?,
        )
    } else {
        None
    })
}

pub(super) fn resolved(files: &Files, config: &Config) -> Result<Config, Error> {
    let lock = lock(files)?;
    let replace = |source: &mut AssetRef| -> Result<(), Error> {
        if let Some(key) = source.source_key() {
            let entry = lock
                .as_ref()
                .and_then(|l| l.entries.get(&key))
                .ok_or_else(|| Error::Invalid("missing historical resolution".into()))?;
            if source.pin().is_some_and(|pin| *pin != entry.sha256) {
                return Err(Error::Conflict);
            }
            *source = AssetRef::Hash {
                asset: entry.sha256,
            };
        }
        Ok(())
    };
    let resolve_call = |call: &mut Invoke| -> Result<(), Error> {
        if call.action == "audio.play" {
            let sound = call
                .params
                .get_mut("sound")
                .ok_or_else(|| Error::Invalid("audio.play requires a sound".into()))?;
            let mut source = serde_json::from_value(sound.take())?;
            replace(&mut source)?;
            *sound = serde_json::to_value(source)?;
        }
        Ok(())
    };
    let mut result = config.clone();
    for profile in result.profiles.values_mut() {
        for (_, icon) in profile.overrides.icons_mut() {
            if let Icon::Asset(source) = icon {
                replace(source)?;
            }
        }
        for (_, call) in profile.overrides.invocations_mut() {
            resolve_call(call)?;
        }
    }
    for button in result.buttons.values_mut() {
        if let Some(Icon::Asset(icon)) = &mut button.icon {
            replace(icon)?;
        }
        for step in button
            .actions
            .iter_mut()
            .chain(button.variants.iter_mut().flat_map(|v| &mut v.actions))
        {
            if let ActionStep::Invoke(call) = step {
                resolve_call(call)?;
            }
        }
    }
    Ok(result)
}

pub(super) fn verify_snapshot(store: &Store, files: &Files, config: &Config) -> Result<(), Error> {
    let refs = requests(&resolved(files, config)?)?;
    if !refs.is_empty() {
        run(async { Ok(spil_resolve::plan(store, &refs).await?) })?;
    }
    Ok(())
}
