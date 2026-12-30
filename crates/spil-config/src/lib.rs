//! Revision-bound plans shared by the command line and the running hub.
use serde::{Deserialize, Serialize};
use spil_config_files::Files;
use spil_model::config::Config;
use std::path::{Path, PathBuf};
use ts_rs::TS;

mod disk;
mod media;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("configuration changed; review a new plan")]
    Conflict,
    #[error("configuration already has a writer")]
    Busy,
    #[error("{0}")]
    Invalid(String),
    #[error("configuration I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("configuration rollback failed, inspect the working tree: {0}")]
    Rollback(std::io::Error),
    #[error(transparent)]
    Files(#[from] spil_config_files::Error),
    #[error(transparent)]
    History(#[from] spil_history::Error),
    #[error("invalid configuration value")]
    Json(#[from] serde_json::Error),
    #[error("asset storage failed")]
    Store(#[from] spil_assets::Error),
    #[error("could not resolve all assets; review the asset audit")]
    Assets(#[from] spil_resolve::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ConfigDraft {
    pub base: String,
    pub config: Config,
}

#[derive(Debug, Serialize, TS)]
pub struct ConfigPlan {
    pub base: String,
    pub token: String,
    pub changes: Vec<spil_config_files::Change>,
    pub errors: Vec<String>,
    pub assets: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ConfigApply {
    pub base: String,
    pub config: Config,
    pub token: String,
    pub message: String,
}

#[derive(Debug)]
pub struct Workspace {
    root: PathBuf,
    private: PathBuf,
    store: spil_assets::Store,
    head: Option<String>,
    saved: Files,
    active: Config,
}

/// Hold this guard across any operation publishing a new asset lock or revision.
pub fn acquire(root: &Path) -> Result<std::fs::File, Error> {
    use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
    use cap_std::fs::{Dir, OpenOptions};
    let dir = Dir::open_ambient_dir(root, cap_std::ambient_authority())?;
    let file = dir
        .open_with(
            ".spil-writer",
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .nonblock(true)
                .follow(FollowSymlinks::No),
        )?
        .into_std();
    if !file.metadata()?.is_file() {
        return Err(Error::Busy);
    }
    file.try_lock().map_err(|_| Error::Busy)?;
    Ok(file)
}

impl Workspace {
    pub fn open(root: &Path, private: &Path) -> Result<Self, Error> {
        let store = spil_assets::Store::open(root)?;
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.recursive(true).create(private)?;
        let root = root.canonicalize()?;
        let private = private.canonicalize()?;
        if root.starts_with(&private) || private.starts_with(&root) {
            return Err(Error::Invalid(
                "keep configuration and private state separate".into(),
            ));
        }
        let head = spil_history::head(&root)?;
        let saved = match &head {
            Some(id) => spil_history::snapshot(&root, id)?,
            None => Files::new(),
        };
        let active = disk::parse(&saved)?;
        Ok(Self {
            root,
            private,
            store,
            head,
            saved,
            active,
        })
    }

    pub fn revision(&self) -> &str {
        self.head.as_deref().unwrap_or("initial")
    }
    pub fn config(&self) -> &Config {
        &self.active
    }
    /// Resolve against the committed lock, never an unvalidated working copy.
    pub fn resolved(&self) -> Result<Config, Error> {
        media::resolved(&self.saved, &self.active)
    }
    pub fn can_undo(&self) -> Result<bool, Error> {
        let Some(id) = &self.head else {
            return Ok(false);
        };
        Ok(spil_history::parent(&self.root, id)?.is_some())
    }
    pub fn draft(&self) -> Result<ConfigDraft, Error> {
        Ok(ConfigDraft {
            base: self.revision().into(),
            config: disk::parse(&disk::read(&self.root)?)?,
        })
    }

    fn check(&self, base: &str) -> Result<(), Error> {
        if self.revision() != base || spil_history::head(&self.root)? != self.head {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub fn plan(&self, draft: &ConfigDraft) -> Result<ConfigPlan, Error> {
        self.check(&draft.base)?;
        let files = disk::read(&self.root)?;
        let mut errors: Vec<String> = draft
            .config
            .validate()
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.to_string())
            .collect();
        let assets = media::preview(&self.store, &draft.config, &mut errors)?;
        let changes = spil_config_files::diff(&self.active, &draft.config);
        // Include uncommitted file edits and reviewed media, not just HEAD.
        let hashes: Vec<_> = files
            .iter()
            .map(|(p, b)| (p, spil_assets::hash(b)))
            .collect();
        let token = spil_assets::hash(&serde_json::to_vec(&(draft, hashes, &assets))?).hex();
        Ok(ConfigPlan {
            base: draft.base.clone(),
            token,
            changes,
            errors,
            assets,
        })
    }

    pub fn apply(&mut self, apply: &ConfigApply, actor: &str) -> Result<String, Error> {
        let _guard = acquire(&self.root)?;
        let files = disk::read(&self.root)?;
        let draft = ConfigDraft {
            base: apply.base.clone(),
            config: apply.config.clone(),
        };
        // A UI edit cannot replace an uncommitted file edit. The CLI
        // explicitly reviews the working tree itself.
        if self.saved != files && disk::parse(&files)? != draft.config {
            return Err(Error::Conflict);
        }
        self.commit(draft, &files, &apply.message, actor, Some(&apply.token))
    }

    fn commit(
        &mut self,
        draft: ConfigDraft,
        files: &Files,
        message: &str,
        actor: &str,
        token: Option<&str>,
    ) -> Result<String, Error> {
        let message = message.trim();
        if message.is_empty() || message.len() > 256 || message.contains(char::is_control) {
            return Err(Error::Invalid("enter a one-line commit message".into()));
        }
        let plan = self.plan(&draft)?;
        if token.is_some_and(|t| t != plan.token) {
            return Err(Error::Conflict);
        }
        if !plan.errors.is_empty() {
            return Err(Error::Invalid(plan.errors.join("; ")));
        }
        let mut next = if token.is_some() {
            spil_config_files::canonical(&draft.config)?
        } else {
            files.clone()
        };
        if &disk::read(&self.root)? != files {
            return Err(Error::Conflict);
        }
        let result = (|| {
            media::apply(
                &self.store,
                &draft.config,
                &self.private,
                actor,
                &plan.assets,
            )?;
            let mut current = disk::read(&self.root)?;
            if let Some(lock) = current.get(disk::LOCK) {
                next.insert(disk::LOCK.into(), lock.clone());
            }
            current.remove(disk::LOCK);
            if current
                .iter()
                .ne(files.iter().filter(|(k, _)| k.as_str() != disk::LOCK))
            {
                return Err(Error::Conflict);
            }
            media::resolved(&next, &draft.config)?;
            if self.head.is_some() && self.saved == next && files == &next {
                return Ok(self.revision().to_owned());
            }
            disk::publish(
                &self.root,
                self.head.as_deref(),
                files,
                &next,
                &format!("{message} ({actor})"),
            )
        })();
        let revision = match result {
            Ok(rev) => rev,
            Err(error) => {
                if !plan.assets.is_empty() {
                    disk::restore_lock(&self.root, files)?;
                }
                return Err(error);
            }
        };
        self.head = Some(revision.clone());
        self.saved = next;
        self.active = draft.config;
        Ok(revision)
    }

    /// External edits are validated before replacing the running revision.
    pub fn refresh(&mut self) -> Result<(), Error> {
        let _guard = acquire(&self.root)?;
        if spil_history::head(&self.root)? != self.head {
            let other = Self::open(&self.root, &self.private)?;
            media::verify_snapshot(&other.store, &other.saved, &other.active)?;
            *self = other;
        }
        let files = disk::read(&self.root)?;
        if self.head.is_some() && files == self.saved {
            return Ok(());
        }
        let draft = ConfigDraft {
            base: self.revision().into(),
            config: disk::parse(&files)?,
        };
        let message = if self.head.is_some() {
            "Import validated configuration edits"
        } else {
            "Initialize Spil configuration"
        };
        self.commit(draft, &files, message, "files", None)?;
        Ok(())
    }

    /// Authorize undo against the immutable parent of the reviewed base.
    pub fn undo_changes_connectors(&self, base: &str) -> Result<bool, Error> {
        self.check(base)?;
        let parent = spil_history::parent(&self.root, base)?.ok_or(Error::Conflict)?;
        let previous = disk::parse(&spil_history::snapshot(&self.root, &parent)?)?;
        Ok(previous.connectors != self.active.connectors
            || previous.templates != self.active.templates
            || previous.template_locks != self.active.template_locks)
    }

    pub fn undo(&mut self, base: &str, actor: &str) -> Result<String, Error> {
        let _guard = acquire(&self.root)?;
        self.check(base)?;
        if self.head.is_none() || disk::read(&self.root)? != self.saved {
            return Err(Error::Conflict);
        }
        let parent = spil_history::parent(&self.root, base)?.ok_or(Error::Conflict)?;
        let previous = spil_history::snapshot(&self.root, &parent)?;
        let config = disk::parse(&previous)?;
        media::verify_snapshot(&self.store, &previous, &config)?;
        let rev = disk::publish(
            &self.root,
            Some(base),
            &self.saved,
            &previous,
            &format!("Undo {base} ({actor})"),
        )?;
        self.saved = previous;
        self.active = config;
        self.head = Some(rev.clone());
        Ok(rev)
    }
}

#[cfg(test)]
mod tests;
