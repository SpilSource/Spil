use std::fs;
use std::io;
use std::path::Path;

use git2::{Repository, RepositoryInitOptions, RepositoryOpenFlags};

use crate::Error;

fn metadata(path: &Path) -> Result<Option<fs::Metadata>, Error> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_symlink() => Err(Error::InvalidRepository),
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

// libgit2 uses ordinary paths for loose objects, refs and reflogs. A symlink
// even several components below .git can redirect a subsequent ref update.
fn check_storage(root: &Path) -> Result<(), Error> {
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if !kind.is_file() {
                return Err(Error::InvalidRepository);
            }
        }
    }
    Ok(())
}

pub(super) fn open(root: &Path) -> Result<Option<Repository>, Error> {
    if root
        .file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case(".git"))
    {
        return Err(Error::InvalidRepository);
    }
    if metadata(root)?.is_none() {
        return Ok(None);
    }
    let git = root.join(".git");
    let Some(dir) = metadata(&git)? else {
        if root.join("HEAD").symlink_metadata().is_ok()
            && root.join("objects").symlink_metadata().is_ok()
            && root.join("refs").symlink_metadata().is_ok()
        {
            return Err(Error::InvalidRepository);
        }
        return Ok(None);
    };
    // Reject gitfiles, linked worktrees and shared object databases before
    // libgit2 can follow their pointers out of this configuration directory.
    if !dir.is_dir() || metadata(&git.join("commondir"))?.is_some() {
        return Err(Error::InvalidRepository);
    }
    for name in ["config", "HEAD", "index", "packed-refs", "shallow"] {
        if metadata(&git.join(name))?.is_some_and(|m| !m.is_file()) {
            return Err(Error::InvalidRepository);
        }
    }
    for name in ["objects", "refs", "logs"] {
        let path = git.join(name);
        if metadata(&path)?.is_some() {
            check_storage(&path)?;
        }
    }
    if metadata(&git.join("objects/info/alternates"))?.is_some() {
        return Err(Error::InvalidRepository);
    }
    let repo = Repository::open_ext(
        &git,
        RepositoryOpenFlags::NO_SEARCH | RepositoryOpenFlags::NO_DOTGIT,
        std::iter::empty::<&Path>(),
    )?;
    if repo.workdir().map(fs::canonicalize).transpose()? != Some(root.canonicalize()?) {
        return Err(Error::InvalidRepository);
    }
    Ok(Some(repo))
}

pub(super) fn init(root: &Path) -> Result<Repository, Error> {
    let mut opts = RepositoryInitOptions::new();
    opts.external_template(false)
        .no_reinit(true)
        .initial_head("main")?;
    Ok(Repository::init_opts(root, &opts)?)
}
