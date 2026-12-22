use std::collections::BTreeSet;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use serde_json::Value;
use spil_assets::Store;
use spil_fetch::Policy;
use spil_model::asset::{AssetHash, AssetKind, AssetPath, AssetRef};
use spil_model::button::Button;
use spil_resolve::{Request, byte_limit};

pub(super) fn private_dir(root: &Path, private: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(private)?;
    ensure!(
        private.symlink_metadata()?.is_dir(),
        "expected a private directory, not a symlink"
    );
    let dir = private.canonicalize()?;
    if root.try_exists()? {
        ensure!(
            !dir.starts_with(root.canonicalize()?),
            "--security-dir must be outside the configuration repository"
        );
    }
    Ok(())
}

pub(super) fn policy(private: &Path) -> Result<Policy> {
    let name = "assets-fetch.json";
    let dir = Dir::open_ambient_dir(private, ambient_authority())?;
    match dir.symlink_metadata(name) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Policy::default()),
        other => ensure!(other?.is_file(), "policy must be a regular file"),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            private.metadata()?.permissions().mode() & 0o077 == 0,
            "private directory requires mode 0700"
        );
        ensure!(
            private.join(name).metadata()?.permissions().mode() & 0o077 == 0,
            "private policy requires mode 0600"
        );
    }
    for ancestor in private.canonicalize()?.ancestors() {
        ensure!(
            !ancestor.join(".git").try_exists()?,
            "keep the private fetch policy outside Git"
        );
    }
    Ok(serde_json::from_slice(&read(
        &dir,
        Path::new(name),
        1024 * 1024,
    )?)?)
}

pub(super) fn add(root: &Path, file: &Path, kind: Option<AssetKind>) -> Result<Request> {
    let name = file
        .file_name()
        .and_then(|s| s.to_str())
        .context("expected a file name")?;
    let path: AssetPath = format!("assets/{name}").parse()?;
    let kind = kind.unwrap_or_else(|| super::default_kind(name));
    let limit = byte_limit(kind);
    ensure!(
        file.symlink_metadata()?.is_file(),
        "expected a regular local file"
    );
    let mut bytes = Vec::new();
    fs::File::open(file)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "file exceeds {limit} bytes");
    spil_media::validate(kind, &bytes)?;
    let assets = Dir::open_ambient_dir(root, ambient_authority())?.open_dir_nofollow("assets")?;
    let mut out = assets
        .open_with(
            name,
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .follow(FollowSymlinks::No),
        )
        .with_context(|| {
            format!("could not create {path}; existing assets cannot be overwritten")
        })?;
    out.write_all(&bytes)?;
    out.sync_all()?;
    Ok(Request {
        source: AssetRef::Path {
            path,
            sha256: Some(spil_assets::hash(&bytes)),
        },
        kind,
    })
}

pub(super) fn buttons(root: &Path) -> Result<Vec<Request>> {
    let dir = Dir::open_ambient_dir(root, ambient_authority())?;
    let buttons = match dir.open_dir_nofollow("buttons") {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    };
    let mut requests = Vec::new();
    walk(buttons, |_, bytes| {
        let button: Button = serde_saphyr::from_slice_with_options(bytes, options())?;
        requests.extend(Request::for_button(&button)?);
        Ok(())
    })?;
    Ok(requests)
}

pub(super) fn roots(root: &Path, store: &Store) -> Result<BTreeSet<AssetHash>> {
    let mut keep = store
        .load_lock()?
        .entries
        .values()
        .map(|e| e.sha256)
        .collect();
    let dir = Dir::open_ambient_dir(root, ambient_authority())?;
    walk(dir, |path, bytes| {
        let value: Value = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            serde_json::from_slice(bytes)?
        } else {
            serde_saphyr::from_slice_with_options(bytes, options())?
        };
        collect(&value, &mut keep);
        Ok(())
    })?;
    Ok(keep)
}

// Include direct hashes and inline pins, even in templates, unrecognized
// connector parameters and soundboard pads with optional icons.
fn collect(value: &Value, keep: &mut BTreeSet<AssetHash>) {
    match value {
        Value::String(s) => keep.extend(s.parse::<AssetHash>().ok()),
        Value::Array(values) => values.iter().for_each(|v| collect(v, keep)),
        Value::Object(object) => {
            for (key, value) in object {
                keep.extend(key.parse::<AssetHash>().ok());
                collect(value, keep);
            }
        }
        _ => {}
    }
}

fn options() -> serde_saphyr::Options {
    serde_saphyr::options! {
        budget: serde_saphyr::budget! { max_documents: 1, max_aliases: 0 },
    }
}

fn walk(dir: Dir, mut visit: impl FnMut(&Path, &[u8]) -> Result<()>) -> Result<()> {
    let mut dirs = vec![(dir, std::path::PathBuf::new())];
    let mut budget = 64 * 1024 * 1024;
    while let Some((dir, base)) = dirs.pop() {
        let mut entries = dir.entries()?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            let path = base.join(&name);
            let ty = entry.file_type()?;
            ensure!(
                !ty.is_symlink(),
                "symlink in configuration: {}",
                path.display()
            );
            if path == Path::new(".git") || path == Path::new("assets/.store") {
                continue;
            }
            if ty.is_dir() {
                dirs.push((dir.open_dir_nofollow(&name)?, path));
            } else if path.extension().is_some_and(|ext| {
                ["yaml", "yml", "json"]
                    .iter()
                    .any(|e| ext.eq_ignore_ascii_case(e))
            }) {
                let bytes = read(&dir, Path::new(&name), budget)?;
                budget -= bytes.len();
                visit(&path, &bytes)
                    .with_context(|| format!("invalid configuration: {}", path.display()))?;
            }
        }
    }
    Ok(())
}

fn read(dir: &Dir, name: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = dir.open_with(
        name,
        OpenOptions::new()
            .read(true)
            .follow(FollowSymlinks::No)
            .nonblock(true),
    )?;
    ensure!(file.metadata()?.is_file(), "expected a regular file");
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "configuration exceeds read budget");
    Ok(bytes)
}
