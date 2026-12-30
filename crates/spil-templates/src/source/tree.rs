use git2::{ObjectType, Oid, Repository, Tree, TreeEntry};

use super::{MIB, Result, Source, SourceError, reference::component};

fn tree(repo: &Repository, id: Oid) -> Result<Tree<'_>> {
    if repo.odb()?.read_header(id)?.0 > MIB {
        return Err(SourceError::Limit);
    }
    Ok(repo.find_tree(id)?)
}

fn directory<'a>(repo: &'a Repository, entry: &TreeEntry<'_>) -> Result<Tree<'a>> {
    if entry.filemode_raw() != 0o040000 {
        return Err(SourceError::UnsafeEntry);
    }
    tree(repo, entry.id())
}

fn peel(repo: &Repository, mut id: Oid) -> Result<Oid> {
    let odb = repo.odb()?;
    for _ in 0..=8 {
        let (size, kind) = odb.read_header(id)?;
        if size > MIB {
            return Err(SourceError::Limit);
        }
        match kind {
            ObjectType::Commit => return Ok(id),
            ObjectType::Tag => id = repo.find_tag(id)?.target_id(),
            _ => return Err(SourceError::InvalidObject),
        }
    }
    Err(SourceError::Limit)
}

pub(super) fn read(repo: &Repository, id: Oid, subpath: Option<&str>) -> Result<Source> {
    let commit = peel(repo, id)?;
    let mut root = tree(repo, repo.find_commit(commit)?.tree_id())?;
    if let Some(path) = subpath {
        for part in path.split('/') {
            root = {
                let entry = root.get_name(part).ok_or(SourceError::MissingSubpath)?;
                directory(repo, &entry)?
            };
        }
    }

    // Charge each occurrence, even if a single blob is referenced many times.
    let mut files = std::collections::BTreeMap::new();
    let odb = repo.odb()?;
    let mut remaining = 16 * MIB;
    let mut add = |path: String, entry: &TreeEntry<'_>| -> Result<()> {
        if !matches!(entry.filemode_raw(), 0o100644 | 0o100755) {
            return Err(SourceError::UnsafeEntry);
        }
        let (size, kind) = odb.read_header(entry.id())?;
        if kind != ObjectType::Blob || files.contains_key(&path) {
            return Err(SourceError::InvalidObject);
        }
        if size > MIB || size > remaining || files.len() >= 4096 {
            return Err(SourceError::Limit);
        }
        remaining -= size;
        files.insert(path, repo.find_blob(entry.id())?.content().to_vec());
        Ok(())
    };
    let manifest = root
        .get_name("template.yaml")
        .ok_or(SourceError::MissingManifest)?;
    add("template.yaml".into(), &manifest)?;
    if let Some(contexts) = root.get_name("contexts.yaml") {
        add("contexts.yaml".into(), &contexts)?;
    }
    for name in ["buttons", "pages", "profiles"] {
        let Some(entry) = root.get_name(name) else {
            continue;
        };
        for item in &directory(repo, &entry)? {
            if !item.name_bytes().ends_with(b".yaml") {
                continue;
            }
            let file = item
                .name()
                .ok()
                .filter(|s| component(s))
                .ok_or(SourceError::UnsafeEntry)?;
            add(format!("{name}/{file}"), &item)?;
        }
    }
    Ok(Source {
        commit: commit.to_string(),
        files,
    })
}
