use std::{
    collections::HashSet,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use spil_model::asset::AssetKind;
use spil_protocol::AssetHash;
use tokio::sync::{RwLock, Semaphore};

use crate::{
    api::audio::{AudioSettings, SoundPad},
    security::HttpResult,
};

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("use separate, non-overlapping directories for configuration and private state")]
    Overlap,
    #[error("could not initialize asset store")]
    Store,
    #[error("soundboard I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid soundboard.json")]
    Invalid,
    #[error("missing, corrupt or incompatible media on pad {0}")]
    InvalidMedia(String),
}

pub fn check_directories(root: &Path, private: &Path) -> Result<(), AudioError> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(private)?;
    builder.create(root)?;
    let root = root.canonicalize()?;
    let private = private.canonicalize()?;
    if private.starts_with(&root) || root.starts_with(private) {
        return Err(AudioError::Overlap);
    }
    Ok(())
}

#[derive(Debug, Default, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Library {
    pub settings: AudioSettings,
    pub pads: Vec<SoundPad>,
}

impl Library {
    fn valid(&self) -> bool {
        let gains = |a: f64, b: f64| (0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b);
        let mut ids = HashSet::new();
        gains(self.settings.monitor, self.settings.mic)
            && self.pads.len() <= 128
            && self.pads.iter().all(|p| {
                ids.insert(&p.id)
                    && !p.label.trim().is_empty()
                    && p.label.len() <= 96
                    && !p.label.contains(char::is_control)
                    && gains(p.monitor, p.mic)
            })
    }
}

#[derive(Debug)]
pub(crate) struct Audio {
    pub(super) state: RwLock<Library>,
    pub(crate) store: spil_assets::Store,
    pub(super) tone: AssetHash,
    pub(super) cache: std::sync::Mutex<super::content::Cache>,
    pub(super) live: super::live::Live,
    pub(crate) root: PathBuf,
    workers: Arc<Semaphore>,
}

impl Audio {
    pub(super) fn open(root: &Path) -> Result<Self, AudioError> {
        let store = spil_assets::Store::open(root).map_err(|_| AudioError::Store)?;
        let path = root.join("soundboard.json");
        let state: Library = if path.try_exists()? {
            use cap_fs_ext::{FollowSymlinks, OpenOptions, OpenOptionsFollowExt};
            let dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority())?;
            let mut options = OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            if !path.symlink_metadata()?.is_file() {
                return Err(AudioError::Invalid);
            }
            let mut bytes = Vec::new();
            dir.open_with("soundboard.json", &options)?
                .take(256 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 256 * 1024 {
                return Err(AudioError::Invalid);
            }
            serde_json::from_slice(&bytes).map_err(|_| AudioError::Invalid)?
        } else {
            Library::default()
        };
        if !state.valid() {
            return Err(AudioError::Invalid);
        }
        let mut sounds = HashSet::new();
        let mut icons = HashSet::new();
        for pad in &state.pads {
            let invalid = || AudioError::InvalidMedia(pad.id.to_string());
            let verify = |hash, kind| {
                let bytes = store.read(hash).map_err(|_| invalid())?;
                spil_media::validate(kind, &bytes).map_err(|_| invalid())
            };
            if sounds.insert(pad.sound) {
                verify(pad.sound, AssetKind::Sound)?;
            }
            if let Some(icon) = pad.icon
                && icons.insert(icon)
            {
                verify(icon, AssetKind::Icon)?;
            }
        }
        let tone = spil_assets::hash(&tone());
        Ok(Self {
            state: RwLock::new(state),
            store,
            tone,
            root: root.into(),
            workers: Arc::new(Semaphore::new(4)),
            cache: Default::default(),
            live: Default::default(),
        })
    }

    pub(super) fn validate(&self, hash: AssetHash, kind: AssetKind) -> HttpResult<()> {
        let bytes = self
            .store
            .read(hash)
            .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        spil_media::validate(kind, &bytes).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        Ok(())
    }

    pub(super) async fn work<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&Self) -> HttpResult<T> + Send + 'static,
    ) -> HttpResult<T> {
        let permit = self
            .workers
            .clone()
            .try_acquire_owned()
            .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
        let audio = self.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            f(&audio)
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    }

    pub(super) async fn edit(
        self: &Arc<Self>,
        change: impl FnOnce(&mut Library) -> HttpResult<()> + Send + 'static,
    ) -> HttpResult<StatusCode> {
        // Keep the write and publication together even if the HTTP caller disconnects.
        self.work(move |audio| {
            let mut state = audio.state.blocking_write();
            let mut next = state.clone();
            change(&mut next)?;
            if !next.valid() {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            let save = || -> std::io::Result<()> {
                let mut file = tempfile::NamedTempFile::new_in(&audio.root)?;
                serde_json::to_writer_pretty(&mut file, &next)?;
                writeln!(file)?;
                file.as_file().sync_all()?;
                file.persist(audio.root.join("soundboard.json"))?;
                Ok(())
            };
            save().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            audio.live.remove_if_missing(&next);
            *state = next;
            Ok(StatusCode::NO_CONTENT)
        })
        .await
    }
}

// Half-second mono PCM chime at -18 dBFS with a short fade at each end.
pub(super) fn tone() -> Vec<u8> {
    const COUNT: u32 = 12000;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + COUNT * 2).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend(24000u32.to_le_bytes());
    bytes.extend(48000u32.to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data");
    bytes.extend((COUNT * 2).to_le_bytes());
    for i in 0..COUNT {
        let envelope = i.min(COUNT - 1 - i).min(480) as f32 / 480.;
        let phase = std::f32::consts::TAU * 660. * i as f32 / 24000.;
        bytes.extend(((phase.sin() * 4096. * envelope) as i16).to_le_bytes());
    }
    bytes
}
