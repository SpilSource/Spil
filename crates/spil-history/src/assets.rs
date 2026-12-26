use std::collections::BTreeMap;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Mutex;

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};
use git2::{Index, Oid, Repository};
use spil_model::asset::{AssetHash, AssetPath};

use crate::{Error, insert};

const LIMIT: u64 = 10 * 1024 * 1024;
const CAS: &str = "assets/.store/sha256";

fn digest(path: &str) -> Option<AssetHash> {
    let (shard, hex) = path.strip_prefix(CAS)?.strip_prefix('/')?.split_once('/')?;
    if shard.len() != 2 || !hex.starts_with(shard) {
        return None;
    }
    format!("sha256:{hex}").parse().ok()
}

pub(super) fn managed(path: &str) -> bool {
    digest(path).is_some() || path.parse::<AssetPath>().is_ok()
}

fn directory(path: &str) -> bool {
    if path == "assets/.store" || path == CAS {
        return true;
    }
    if let Some(shard) = path.strip_prefix("assets/.store/sha256/") {
        return shard.len() == 2
            && shard
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    }
    format!("{path}/a.png").parse::<AssetPath>().is_ok()
}

pub(super) fn add(root: &Path, repo: &Repository, index: &mut Index) -> Result<(), Error> {
    let root = Dir::open_ambient_dir(root, cap_std::ambient_authority())?;
    match root.open_dir_nofollow("assets") {
        Ok(dir) => walk(&dir, "assets", repo, index),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn walk(dir: &Dir, prefix: &str, repo: &Repository, index: &mut Index) -> Result<(), Error> {
    for entry in dir.entries()? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let path = format!("{prefix}/{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() && directory(&path) {
            walk(&dir.open_dir_nofollow(name)?, &path, repo, index)?;
        } else if kind.is_file() && managed(&path) {
            let file = dir.open_with(
                name,
                OpenOptions::new()
                    .read(true)
                    .nonblock(true)
                    .follow(FollowSymlinks::No),
            )?;
            let meta = file.metadata()?;
            if !meta.is_file() || meta.nlink() != 1 || meta.len() > LIMIT {
                return Err(Error::InvalidAsset(path));
            }
            let mut bytes = Vec::with_capacity(meta.len() as usize);
            if file.take(LIMIT + 1).read_to_end(&mut bytes)? as u64 > LIMIT {
                return Err(Error::InvalidAsset(path));
            }
            let actual = spil_assets::hash(&bytes);
            if digest(&path).is_some_and(|expected| actual != expected) {
                return Err(Error::InvalidAsset(path));
            }
            insert(index, &path, blob(repo, actual, &bytes)?)?;
        }
    }
    Ok(())
}

// Always verify the bytes, but avoid the second (Git) hash and compression
// across applies and when an authored source is also present in the CAS.
fn blob(repo: &Repository, hash: AssetHash, bytes: &[u8]) -> Result<Oid, Error> {
    static IDS: Mutex<BTreeMap<AssetHash, Oid>> = Mutex::new(BTreeMap::new());
    let cached = IDS.lock().ok().and_then(|ids| ids.get(&hash).copied());
    if let Some(id) = cached
        && id.object_format() == repo.object_format()
        && repo.odb()?.exists(id)
    {
        return Ok(id);
    }
    let id = repo.blob(bytes)?;
    if let Ok(mut ids) = IDS.lock() {
        if ids.len() >= 4096 {
            ids.clear();
        }
        ids.insert(hash, id);
    }
    Ok(id)
}
