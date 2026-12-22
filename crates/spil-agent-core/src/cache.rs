use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use spil_protocol::AssetHash;
use tempfile::Builder;

pub const MAX_SOUND_BYTES: usize = 10 * 1024 * 1024;
const MAX_ENTRIES: usize = 2048;

pub struct VerifiedSound {
    pub(crate) hash: AssetHash,
    pub(crate) bytes: Vec<u8>,
}

impl std::fmt::Debug for VerifiedSound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifiedSound")
            .field("hash", &self.hash)
            .finish_non_exhaustive()
    }
}

impl VerifiedSound {
    pub fn verify(hash: AssetHash, bytes: Vec<u8>) -> io::Result<Self> {
        if bytes.is_empty()
            || bytes.len() > MAX_SOUND_BYTES
            || AssetHash::from_digest(Sha256::digest(&bytes).into()) != hash
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self { hash, bytes })
    }
}

// The sequence in the filename persists exact LRU order with one atomic rename,
// independent of clock changes and filesystem timestamp granularity.
#[derive(Debug, Clone, Copy)]
struct Entry {
    sequence: u64,
    hash: AssetHash,
    size: usize,
}

impl Entry {
    fn path(self, dir: &Path) -> PathBuf {
        dir.join(format!("{}-{}", self.sequence, self.hash.hex()))
    }

    fn read(self, dir: &Path) -> io::Result<VerifiedSound> {
        let path = self.path(dir);
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() != self.size as u64 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = Vec::with_capacity(self.size);
        File::open(path)?
            .take(self.size as u64 + 1)
            .read_to_end(&mut bytes)?;
        VerifiedSound::verify(self.hash, bytes)
    }
}

#[derive(Debug)]
pub struct SoundCache {
    root: PathBuf,
    lock: File,
    limit: usize,
    entries: VecDeque<Entry>,
    bytes: usize,
}

impl Drop for SoundCache {
    fn drop(&mut self) {
        // A concurrently spawned child may briefly retain the descriptor until exec.
        let _ = self.lock.unlock();
    }
}

impl SoundCache {
    pub fn open(root: &Path, limit: usize) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        if !root.symlink_metadata()?.is_dir() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(".lock"))?;
        lock.try_lock()?;
        let mut cache = Self {
            root: root.into(),
            lock,
            limit,
            entries: VecDeque::new(),
            bytes: 0,
        };
        for item in fs::read_dir(root)? {
            let item = item?;
            let name = item.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with(".partial-") {
                fs::remove_file(item.path())?;
                continue;
            }
            let Some((seq, hex)) = name.split_once('-') else {
                continue;
            };
            let (Ok(sequence), Ok(hash)) = (seq.parse(), format!("sha256:{hex}").parse()) else {
                continue;
            };
            let size = item.metadata()?.len() as usize;
            let entry = Entry {
                sequence,
                hash,
                size,
            };
            if entry.path(root) != item.path() {
                continue;
            }
            if size > limit.min(MAX_SOUND_BYTES) || entry.read(root).is_err() {
                fs::remove_file(item.path())?;
                continue;
            }
            cache.bytes += size;
            cache.entries.push_back(entry);
        }
        cache
            .entries
            .make_contiguous()
            .sort_unstable_by_key(|e| e.sequence);
        cache.trim(0, 0)?;
        Ok(cache)
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    fn sequence(&self) -> io::Result<u64> {
        self.entries
            .back()
            .map_or(0, |e| e.sequence)
            .checked_add(1)
            .ok_or_else(|| io::ErrorKind::InvalidData.into())
    }

    fn remove(&mut self, index: usize) -> io::Result<()> {
        let entry = self.entries[index];
        match fs::remove_file(entry.path(&self.root)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => (),
        }
        self.entries.remove(index);
        self.bytes -= entry.size;
        Ok(())
    }

    fn trim(&mut self, extra_bytes: usize, extra_entries: usize) -> io::Result<()> {
        while self.bytes + extra_bytes > self.limit
            || self.entries.len() + extra_entries > MAX_ENTRIES
        {
            self.remove(0)?;
        }
        Ok(())
    }

    pub fn contains(&self, hash: AssetHash) -> bool {
        self.entries.iter().any(|entry| entry.hash == hash)
    }

    pub fn get(&mut self, hash: AssetHash) -> io::Result<Option<VerifiedSound>> {
        let Some(index) = self.entries.iter().position(|e| e.hash == hash) else {
            return Ok(None);
        };
        let entry = self.entries[index];
        let Ok(sound) = entry.read(&self.root) else {
            self.remove(index)?;
            return Ok(None);
        };
        if index + 1 != self.entries.len() {
            let recent = Entry {
                sequence: self.sequence()?,
                ..entry
            };
            fs::rename(entry.path(&self.root), recent.path(&self.root))?;
            self.entries.remove(index);
            self.entries.push_back(recent);
        }
        Ok(Some(sound))
    }

    pub fn insert(&mut self, hash: AssetHash, bytes: Vec<u8>) -> io::Result<VerifiedSound> {
        let size = bytes.len();
        if size > self.limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let sound = VerifiedSound::verify(hash, bytes)?;
        let entry = Entry {
            sequence: self.sequence()?,
            hash,
            size,
        };
        if let Some(index) = self.entries.iter().position(|e| e.hash == hash) {
            self.remove(index)?;
        }
        self.trim(size, 1)?;
        let mut file = Builder::new().prefix(".partial-").tempfile_in(&self.root)?;
        file.write_all(&sound.bytes)?;
        file.persist(entry.path(&self.root))?;
        self.entries.push_back(entry);
        self.bytes += size;
        Ok(sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::fs;

    fn hash(data: &[u8]) -> AssetHash {
        AssetHash::from_digest(Sha256::digest(data).into())
    }

    #[test]
    fn byte_budget_evicts_least_recently_played_across_restarts() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let open = || SoundCache::open(dir.path(), 7);
        let mut cache = open()?;
        let (a, b, c) = (hash(b"aaa"), hash(b"bbb"), hash(b"cccc"));
        cache.insert(a, b"aaa".to_vec())?;
        cache.insert(b, b"bbb".to_vec())?;
        assert_eq!(cache.get(a)?.map(|s| s.bytes), Some(b"aaa".to_vec()));
        drop(cache);
        let mut cache = open()?;
        cache.insert(c, b"cccc".to_vec())?;
        assert_eq!(cache.bytes(), 7);
        assert!(cache.get(b)?.is_none());
        assert!(cache.get(a)?.is_some());
        assert_eq!(cache.get(c)?.map(|s| s.hash), Some(c));
        drop(cache);
        let mut smaller = SoundCache::open(dir.path(), 4)?;
        assert_eq!(smaller.bytes(), 4);
        assert!(smaller.get(a)?.is_none());
        assert!(smaller.get(c)?.is_some());
        Ok(())
    }

    #[test]
    fn invalid_downloads_do_not_evict_or_replace_a_good_entry() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut cache = SoundCache::open(dir.path(), 4)?;
        let a = hash(b"good");
        cache.insert(a, b"good".to_vec())?;
        assert!(cache.insert(a, b"evil".to_vec()).is_err());
        assert!(cache.insert(hash(b""), vec![]).is_err());
        assert!(cache.insert(hash(b"large"), b"large".to_vec()).is_err());
        assert_eq!(cache.get(a)?.map(|s| s.bytes), Some(b"good".to_vec()));
        assert_eq!(cache.bytes(), 4);
        Ok(())
    }

    #[test]
    fn cache_hits_reverify_the_actual_bytes_before_playback() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut cache = SoundCache::open(dir.path(), 4)?;
        let a = hash(b"good");
        cache.insert(a, b"good".to_vec())?;
        let blob = fs::read_dir(dir.path())?
            .flatten()
            .find(|f| f.file_name().to_string_lossy().contains(&a.hex()));
        assert!(blob.is_some());
        let path = blob.unwrap().path();
        fs::write(&path, b"evil")?;
        assert!(cache.get(a)?.is_none());
        assert_eq!(cache.bytes(), 0);
        assert!(!path.exists());
        Ok(())
    }
}
