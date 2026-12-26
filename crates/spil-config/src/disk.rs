use std::io::{self, Read, Write};
use std::path::Path;

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};
use spil_config_files::Files;
use uuid::Uuid;

use crate::Error;

pub(super) const LOCK: &str = "assets.lock.yaml";

fn directory(root: &Path) -> io::Result<Dir> {
    Dir::open_ambient_dir(root, cap_std::ambient_authority())
}

pub(super) fn read(root: &Path) -> Result<Files, Error> {
    let mut files = spil_config_files::read(root)?;
    let opts = OpenOptions::new()
        .read(true)
        .nonblock(true)
        .follow(FollowSymlinks::No)
        .clone();
    let file = match directory(root)?.open_with(LOCK, &opts) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(files),
        Err(e) => return Err(e.into()),
    };
    const LIMIT: u64 = 16 * 1024 * 1024;
    if !file.metadata()?.is_file() {
        return Err(Error::Invalid("invalid asset lock".into()));
    }
    let mut bytes = Vec::new();
    if file.take(LIMIT + 1).read_to_end(&mut bytes)? as u64 > LIMIT {
        return Err(Error::Invalid("asset lock too large".into()));
    }
    files.insert(LOCK.into(), bytes);
    Ok(files)
}

pub(super) fn parse(files: &Files) -> Result<spil_model::config::Config, Error> {
    let docs = files
        .iter()
        .filter(|(p, _)| p.as_str() != LOCK)
        .map(|(p, b)| (p.clone(), b.clone()))
        .collect();
    Ok(spil_config_files::parse(&docs)?)
}

// Each rename is relative to an open directory, never through an authored
// symlink. Write new files before taking obsolete paths out of the tree.
fn write(root: &Path, path: &str, bytes: Option<&[u8]>) -> io::Result<()> {
    let mut dir = directory(root)?;
    let mut parts = path.split('/');
    let name = parts.next_back().ok_or(io::ErrorKind::InvalidInput)?;
    for part in parts {
        if part.starts_with('.') || part.contains(['\\', ':']) || part.is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if let Err(e) = dir.create_dir(part)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        dir = dir.open_dir_nofollow(part)?;
    }
    if name.starts_with('.') || name.contains(['\\', ':']) || name.is_empty() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let Some(bytes) = bytes else {
        return match dir.remove_file(name) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    };
    let temp = format!(".{}.tmp", Uuid::new_v4());
    let mut file = dir.open_with(&temp, OpenOptions::new().write(true).create_new(true))?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| dir.rename(&temp, &dir, name));
    if result.is_err() {
        let _ = dir.remove_file(&temp);
    }
    result
}

pub(super) fn restore_lock(root: &Path, old: &Files) -> Result<(), Error> {
    write(root, LOCK, old.get(LOCK).map(Vec::as_slice))?;
    Ok(())
}

pub(super) fn publish(
    root: &Path,
    base: Option<&str>,
    old: &Files,
    next: &Files,
    message: &str,
) -> Result<String, Error> {
    let mut done = Vec::new();
    let result = (|| -> Result<String, Error> {
        let changed = next.keys().filter(|p| next.get(*p) != old.get(*p));
        let removed = old.keys().filter(|p| !next.contains_key(*p));
        for path in changed.chain(removed) {
            write(root, path, next.get(path).map(Vec::as_slice))?;
            done.push(path.clone());
        }
        if &read(root)? != next {
            return Err(Error::Conflict);
        }
        Ok(spil_history::commit(root, base, next, message)?)
    })();
    if result.is_err() {
        for path in done.iter().rev() {
            write(root, path, old.get(path).map(Vec::as_slice)).map_err(Error::Rollback)?;
        }
    }
    result
}
