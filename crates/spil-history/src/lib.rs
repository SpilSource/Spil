//! Local configuration history. The caller serializes writers and owns worktree
//! updates. Only asset sources are read from disk; configuration comes from memory.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use git2::{
    Commit, ErrorCode, Index, IndexEntry, IndexTime, Oid, Repository, RepositoryState, Signature,
};

mod assets;
mod repository;

pub type Files = BTreeMap<String, Vec<u8>>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("configuration history changed; review a new plan")]
    Stale,
    #[error("finish the current Git operation and commit or unstage changes before applying")]
    DirtyIndex,
    #[error("expected a standalone Git repository in the configuration directory")]
    InvalidRepository,
    #[error("expected a full commit ID")]
    InvalidRevision,
    #[error("invalid config path: {0}")]
    InvalidPath(String),
    #[error("configuration exceeds import limits at {0}")]
    TooLarge(String),
    #[error("invalid or oversized media: {0}")]
    InvalidAsset(String),
    #[error("history I/O: {0}")]
    Io(#[from] io::Error),
    #[error("configuration history: {0}")]
    Git(#[from] git2::Error),
}

const LOCK: &str = "assets.lock.yaml";

fn config(path: &str) -> bool {
    let Some((collection, rest)) = path.split_once('/') else {
        return matches!(
            path,
            "contexts.yaml"
                | "machines.yaml"
                | "app-aliases.yaml"
                | "surfaces.yaml"
                | "templates.yaml"
                | "spil.lock"
                | LOCK
        );
    };
    matches!(collection, "buttons" | "pages" | "profiles" | "connectors")
        && matches!(rest.rsplit_once('.'), Some((_, "yaml" | "yml" | "json")))
        && rest.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.contains(['\\', ':'])
                && !part.chars().any(char::is_control)
        })
}

// Match the working-tree reader's limits before allocating imported blobs.
#[derive(Default)]
struct Budget {
    count: usize,
    bytes: usize,
}

impl Budget {
    fn charge(&mut self, path: &str, size: usize) -> Result<(), Error> {
        const MIB: usize = 1024 * 1024;
        if path == LOCK {
            if size > 16 * MIB {
                return Err(Error::TooLarge(path.to_owned()));
            }
        } else {
            self.count += 1;
            self.bytes = self.bytes.saturating_add(size);
            if size > MIB || self.bytes > 16 * MIB || self.count > 4096 {
                return Err(Error::TooLarge(path.to_owned()));
            }
        }
        Ok(())
    }
}

fn tip(repo: &Repository) -> Result<Option<Commit<'_>>, Error> {
    match repo.head() {
        Ok(reference) => Ok(Some(reference.peel_to_commit()?)),
        Err(e) if e.code() == ErrorCode::UnbornBranch => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Missing repositories and unborn branches both have no revision.
pub fn head(root: &Path) -> Result<Option<String>, Error> {
    let Some(repo) = repository::open(root)? else {
        return Ok(None);
    };
    Ok(tip(&repo)?.map(|c| c.id().to_string()))
}

fn revision<'a>(repo: &'a Repository, id: &str) -> Result<Commit<'a>, Error> {
    let oid = Oid::from_str_ext(id, repo.object_format()).map_err(|_| Error::InvalidRevision)?;
    if oid.to_string() != id {
        return Err(Error::InvalidRevision);
    }
    Ok(repo.find_commit(oid)?)
}

/// Read only configuration blobs, never link targets, media or arbitrary paths.
pub fn snapshot(root: &Path, id: &str) -> Result<Files, Error> {
    let repo = repository::open(root)?.ok_or(Error::InvalidRepository)?;
    let mut index = Index::new_ext(repo.object_format())?;
    index.read_tree(&revision(&repo, id)?.tree()?)?;
    let mut files = Files::new();
    let mut budget = Budget::default();
    let odb = repo.odb()?;
    for entry in index.iter() {
        if matches!(entry.mode, 0o100644 | 0o100755)
            && let Ok(path) = String::from_utf8(entry.path)
            && config(&path)
        {
            budget.charge(&path, odb.read_header(entry.id)?.0)?;
            files.insert(path, repo.find_blob(entry.id)?.content().to_vec());
        }
    }
    Ok(files)
}

pub fn parent(root: &Path, id: &str) -> Result<Option<String>, Error> {
    let repo = repository::open(root)?.ok_or(Error::InvalidRepository)?;
    Ok(revision(&repo, id)?
        .parent_ids()
        .next()
        .map(|oid| oid.to_string()))
}

fn insert(index: &mut Index, path: &str, id: Oid) -> Result<(), Error> {
    let before = index.len();
    index.add(&IndexEntry {
        path: path.as_bytes().to_vec(),
        mode: 0o100644,
        id,
        ctime: IndexTime::new(0, 0),
        mtime: IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        uid: 0,
        gid: 0,
        file_size: 0,
        flags: 0,
        flags_extended: 0,
    })?;
    // libgit2 may silently replace a file with a directory or vice versa.
    if index.len() != before + 1 {
        return Err(Error::InvalidPath(path.to_owned()));
    }
    Ok(())
}

/// Replace the complete managed set. Never stage arbitrary worktree contents.
pub fn commit(
    root: &Path,
    base: Option<&str>,
    files: &Files,
    message: &str,
) -> Result<String, Error> {
    let repo = match repository::open(root)? {
        Some(repo) => repo,
        None if base.is_some() => return Err(Error::Stale),
        None => repository::init(root)?,
    };
    let previous = tip(&repo)?;
    if previous.as_ref().map(|c| c.id().to_string()).as_deref() != base {
        return Err(Error::Stale);
    }
    let mut index = repo.index()?;
    if repo.state() != RepositoryState::Clean
        || index.has_conflicts()
        || match &previous {
            Some(c) => index.write_tree()? != c.tree_id(),
            None => !index.is_empty(),
        }
    {
        return Err(Error::DirtyIndex);
    }

    let mut budget = Budget::default();
    for (path, bytes) in files {
        if !config(path) {
            return Err(Error::InvalidPath(path.clone()));
        }
        budget.charge(path, bytes.len())?;
    }
    let managed: Vec<_> = index
        .iter()
        .filter_map(|entry| String::from_utf8(entry.path).ok())
        .filter(|path| config(path) || assets::managed(path))
        .collect();
    for path in managed {
        index.remove(Path::new(&path), 0)?;
    }
    for (path, bytes) in files {
        insert(&mut index, path, repo.blob(bytes)?)?;
    }
    assets::add(root, &repo, &mut index)?;

    let tree = repo.find_tree(index.write_tree()?)?;
    let sig = Signature::now("Spil", "spil@localhost")?;
    let parents: Vec<_> = previous.iter().collect();
    // Publish HEAD last: an index lock must not turn a failed apply into a commit.
    index.write()?;
    match repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parents) {
        Ok(id) => Ok(id.to_string()),
        Err(e) => {
            match previous {
                Some(c) => index.read_tree(&c.tree()?)?,
                None => index.clear()?,
            }
            index.write()?;
            Err(e.into())
        }
    }
}
