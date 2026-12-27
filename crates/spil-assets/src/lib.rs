//! Repository-local, content-addressed asset storage.

use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use sha2::{Digest, Sha256};
use spil_model::asset::{AssetHash, AssetLockFile, AssetPath};
use uuid::Uuid;

const LOCK: &str = "assets.lock.yaml";
const HEADER: &str = "# yaml-language-server: $schema=../schemas/assets.lock.schema.json\n";
const LOCK_LIMIT: usize = 16 * 1024 * 1024;
// The largest supported asset kind is audio. Apply the same ceiling on git import.
const BLOB_LIMIT: usize = 10 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("asset I/O: {0}")]
    Io(#[from] io::Error),
    #[error("expected a regular file")]
    NotFile,
    #[error("file exceeds {limit} bytes")]
    TooLarge { limit: usize },
    #[error("asset hash mismatch: expected {expected}, found {actual}")]
    HashMismatch {
        expected: AssetHash,
        actual: AssetHash,
    },
    #[error("invalid assets.lock.yaml: {0}")]
    InvalidLock(#[source] Box<serde_saphyr::Error>),
    #[error("cannot serialize assets.lock.yaml: {0}")]
    SerializeLock(#[from] serde_saphyr::SerializeError),
}

pub fn hash(bytes: &[u8]) -> AssetHash {
    AssetHash::from_digest(Sha256::digest(bytes).into())
}

/// Open capabilities, anchored at the repository supplied by the caller.
#[derive(Debug)]
pub struct Store {
    root: Dir,
    assets: Dir,
    blobs: Dir,
}

impl Store {
    /// The caller selects the trusted parent of `spil.d`. Starting at
    /// `spil.d` itself, open each component separately without following links.
    pub fn open(root: &Path) -> Result<Self, Error> {
        let root = if let (Some(parent), Some(name)) = (root.parent(), root.file_name()) {
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            Dir::create_ambient_dir_all(parent, ambient_authority())?;
            let parent = Dir::open_ambient_dir(parent, ambient_authority())?;
            ensure_dir(&parent, name)?
        } else {
            Dir::open_ambient_dir(root, ambient_authority())?
        };
        let assets = ensure_dir(&root, "assets")?;
        let blobs = ensure_dir(&ensure_dir(&assets, ".store")?, "sha256")?;
        Ok(Self {
            root,
            assets,
            blobs,
        })
    }

    pub fn source(&self, path: &AssetPath, limit: usize) -> Result<Vec<u8>, Error> {
        // AssetPath guarantees the first component is `assets`.
        let mut parts = path.as_str().split('/');
        parts.next();
        let name = parts.next_back().ok_or(Error::NotFile)?;
        let mut dir = self.assets.try_clone()?;
        for component in parts {
            dir = dir.open_dir_nofollow(component)?;
        }
        read_file(&dir, name, limit)
    }

    /// Verify the actual bytes on every read, including freshly cloned blobs.
    pub fn read(&self, hash: AssetHash) -> Result<Vec<u8>, Error> {
        let hex = hash.hex();
        let shard = self.blobs.open_dir_nofollow(&hex[..2])?;
        let bytes = read_file(&shard, &hex, BLOB_LIMIT)?;
        let actual = crate::hash(&bytes);
        if actual != hash {
            return Err(Error::HashMismatch {
                expected: hash,
                actual,
            });
        }
        Ok(bytes)
    }

    pub fn put(&self, bytes: &[u8]) -> Result<AssetHash, Error> {
        if bytes.len() > BLOB_LIMIT {
            return Err(Error::TooLarge { limit: BLOB_LIMIT });
        }
        let id = hash(bytes);
        let hex = id.hex();
        // On Windows a reader can get ACCESS_DENIED while another thread
        // replaces an open blob. Serialize publication per shard and leave
        // verified bytes in place, even across Store handles in the same hub.
        static WRITERS: [Mutex<()>; 256] = [const { Mutex::new(()) }; 256];
        let _writer = WRITERS[usize::from(id.as_bytes()[0])]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let shard = ensure_dir(&self.blobs, &hex[..2])?;
        if read_file(&shard, &hex, bytes.len()).is_ok_and(|stored| stored == bytes) {
            return Ok(id);
        }
        replace(&shard, &hex, bytes)?;
        Ok(id)
    }

    pub fn load_lock(&self) -> Result<AssetLockFile, Error> {
        let bytes = match read_file(&self.root, LOCK, LOCK_LIMIT) {
            Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(AssetLockFile {
                    version: 1,
                    entries: Default::default(),
                });
            }
            result => result?,
        };
        let options = serde_saphyr::options! {
            budget: serde_saphyr::budget! { max_documents: 1, max_aliases: 0 },
        };
        serde_saphyr::from_slice_with_options(&bytes, options)
            .map_err(|e| Error::InvalidLock(Box::new(e)))
    }

    pub fn save_lock(&self, lock: &AssetLockFile) -> Result<(), Error> {
        let mut yaml = String::from(HEADER);
        serde_saphyr::to_fmt_writer(&mut yaml, lock)?;
        if yaml.len() > LOCK_LIMIT {
            return Err(Error::TooLarge { limit: LOCK_LIMIT });
        }
        replace(&self.root, LOCK, yaml.as_bytes())?;
        Ok(())
    }

    /// Sorted names of regular files in their canonical shards.
    pub fn hashes(&self) -> Result<Vec<AssetHash>, Error> {
        self.gc(&BTreeSet::new(), false)
    }

    /// Report corrupt or oversized blobs, preserving them for inspection.
    pub fn scrub(&self) -> Result<Vec<AssetHash>, Error> {
        let mut bad = Vec::new();
        for id in self.hashes()? {
            match self.read(id) {
                Ok(_) => {}
                Err(Error::HashMismatch { .. } | Error::TooLarge { .. }) => bad.push(id),
                Err(e) => return Err(e),
            }
        }
        Ok(bad)
    }

    /// List unreferenced blobs; unlink them only when `delete` is true.
    /// Serialize destructive GC with changes to the caller's reference set.
    pub fn gc(&self, keep: &BTreeSet<AssetHash>, delete: bool) -> Result<Vec<AssetHash>, Error> {
        let mut candidates = Vec::new();
        for entry in self.blobs.entries()? {
            let entry = entry?;
            let prefix = entry.file_name();
            let Some(prefix) = prefix.to_str() else {
                continue;
            };
            if prefix.len() != 2
                || !prefix
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                || !entry.file_type()?.is_dir()
            {
                continue;
            }
            let shard = self.blobs.open_dir_nofollow(prefix)?;
            let start = candidates.len();
            for file in shard.entries()? {
                let file = file?;
                let name = file.file_name();
                if let Some(hex) = name.to_str()
                    && hex.starts_with(prefix)
                    && let Ok(id) = format!("sha256:{hex}").parse::<AssetHash>()
                    && !keep.contains(&id)
                    && file.file_type()?.is_file()
                {
                    candidates.push(id);
                }
            }
            // Finish enumeration before mutating the directory. Unlink only a
            // single component relative to that same, still-open shard.
            if delete {
                for id in &candidates[start..] {
                    shard.remove_file(id.hex())?;
                }
            }
        }
        candidates.sort_unstable();
        Ok(candidates)
    }
}

// Never open the destination for writing: it could be a symlink or hard link.
// Exclusive creation and same-directory rename keep concurrent writers independent.
fn replace(dir: &Dir, name: &str, bytes: &[u8]) -> io::Result<()> {
    let temp = format!(".{}.tmp", Uuid::new_v4());
    let mut file = dir.open_with(&temp, OpenOptions::new().write(true).create_new(true))?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| dir.rename(&temp, dir, name));
    if result.is_err() {
        let _ = dir.remove_file(&temp);
    }
    result
}

fn ensure_dir(parent: &Dir, name: impl AsRef<Path>) -> io::Result<Dir> {
    if let Err(e) = parent.create_dir(&name)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    parent.open_dir_nofollow(name)
}

fn read_file(dir: &Dir, name: &str, limit: usize) -> Result<Vec<u8>, Error> {
    // Nonblocking open avoids waiting for a writer on a FIFO before fstat.
    let file = dir.open_with(
        name,
        OpenOptions::new()
            .read(true)
            .follow(FollowSymlinks::No)
            .nonblock(true),
    )?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(Error::NotFile);
    }
    if metadata.len() > limit as u64 {
        return Err(Error::TooLarge { limit });
    }
    let mut bytes = Vec::new();
    file.take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(Error::TooLarge { limit });
    }
    Ok(bytes)
}
