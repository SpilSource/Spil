use std::io::{self, Read};
use std::path::Path;

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};

use crate::{Budget, Error, FILE_LIMIT, Files, invalid};

const DIRS: [&str; 4] = ["buttons", "pages", "profiles", "connectors"];
const ROOT_FILES: [&str; 6] = [
    "templates.yaml",
    "spil.lock",
    "contexts.yaml",
    "machines.yaml",
    "app-aliases.yaml",
    "surfaces.yaml",
];
const MAX_COMPONENTS: usize = 18;
const MAX_ENTRIES: usize = 16_384;

fn is_config(name: &str) -> bool {
    matches!(
        Path::new(name).extension().and_then(|ext| ext.to_str()),
        Some("yaml" | "yml" | "json")
    )
}

fn check_path(path: &str) -> Result<(), Error> {
    if path.len() > 1024 || path.split('/').count() > MAX_COMPONENTS {
        return Err(invalid(path, "configuration path too long or too deep"));
    }
    if path.split('/').any(|part| {
        part.is_empty()
            || part.starts_with('.')
            || part.contains(['\\', ':'])
            || part.chars().any(char::is_control)
    }) {
        return Err(invalid(path, "unsafe configuration path"));
    }
    Ok(())
}

pub(super) fn kind(path: &str) -> Result<&str, Error> {
    check_path(path)?;
    if ROOT_FILES.contains(&path) {
        return Ok(path);
    }
    if let Some((dir, _)) = path.split_once('/')
        && DIRS.contains(&dir)
        && is_config(path)
    {
        return Ok(dir);
    }
    Err(invalid(path, "unmanaged configuration path"))
}

fn at(path: &str) -> impl FnOnce(io::Error) -> Error + '_ {
    |source| Error::Io {
        path: path.into(),
        source,
    }
}

// The caller chooses the parent; the repository itself must not be a link.
fn open_root(root: &Path) -> io::Result<Dir> {
    if let (Some(parent), Some(name)) = (root.parent(), root.file_name()) {
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        Dir::open_ambient_dir(parent, ambient_authority())?.open_dir_nofollow(name)
    } else {
        Dir::open_ambient_dir(root, ambient_authority())
    }
}

/// Read only managed paths, allowing an absent root or partial tree. Skip
/// dot-prefixed entries. Limit snapshots to 4096 files, 1 MiB per file,
/// 16 MiB total and 16 subdirectories below each collection.
pub fn read(root: &Path) -> Result<Files, Error> {
    let root = match open_root(root) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Files::new()),
        result => result.map_err(at(&root.to_string_lossy()))?,
    };
    let mut scan = Scan::default();
    for name in DIRS {
        let dir = match root.open_dir_nofollow(name) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            result => result.map_err(at(name))?,
        };
        scan.walk(&dir, name)?;
    }
    for name in ROOT_FILES {
        let metadata = match root.symlink_metadata(name) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            result => result.map_err(at(name))?,
        };
        if !metadata.is_file() {
            return Err(invalid(name, "expected a regular file"));
        }
        scan.file(&root, name, name)?;
    }
    Ok(scan.files)
}

#[derive(Default)]
struct Scan {
    files: Files,
    budget: Budget,
    entries: usize,
}

impl Scan {
    fn walk(&mut self, dir: &Dir, base: &str) -> Result<(), Error> {
        for entry in dir.entries().map_err(at(base))? {
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return Err(invalid(base, "too many configuration directory entries"));
            }
            let entry = entry.map_err(at(base))?;
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| invalid(base, "non-UTF-8 file name"))?;
            if name.starts_with('.') {
                continue;
            }
            let path = format!("{base}/{name}");
            let ty = entry.file_type().map_err(at(&path))?;
            if ty.is_symlink() {
                return Err(invalid(&path, "symlink in configuration"));
            }
            if ty.is_dir() {
                check_path(&path)?;
                let child = dir.open_dir_nofollow(name).map_err(at(&path))?;
                self.walk(&child, &path)?;
            } else if is_config(name) {
                check_path(&path)?;
                if !ty.is_file() {
                    return Err(invalid(&path, "expected a regular file"));
                }
                self.file(dir, name, &path)?;
            }
        }
        Ok(())
    }

    fn file(&mut self, dir: &Dir, name: &str, path: &str) -> Result<(), Error> {
        // Check the opened handle too: an entry can change after enumeration.
        let file = dir
            .open_with(
                name,
                OpenOptions::new()
                    .read(true)
                    .follow(FollowSymlinks::No)
                    .nonblock(true),
            )
            .map_err(at(path))?;
        if !file.metadata().map_err(at(path))?.is_file() {
            return Err(invalid(path, "expected a regular file"));
        }
        let mut bytes = Vec::new();
        let remaining = crate::TOTAL_LIMIT - self.budget.bytes;
        file.take(FILE_LIMIT.min(remaining) as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(at(path))?;
        self.budget.charge(path, bytes.len())?;
        self.files.insert(path.into(), bytes);
        Ok(())
    }
}
