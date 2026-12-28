#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use git2::{Oid, Repository, Signature};
use spil_assets::Store;
use spil_history::{Error, Files, commit, head, parent, snapshot};
use tempfile::tempdir;

fn files(paths: &[&str]) -> Files {
    paths
        .iter()
        .map(|p| (p.to_string(), p.as_bytes().to_vec()))
        .collect()
}

fn seed(root: &Path, paths: &[&str]) -> String {
    let repo = Repository::init(root).unwrap();
    let mut index = repo.index().unwrap();
    for path in paths {
        fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        fs::write(root.join(path), path).unwrap();
        index.add_path(Path::new(path)).unwrap();
    }
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let sig = Signature::now("Test", "test@example.org").unwrap();
    repo.commit(Some("HEAD"), &sig, &sig, "seed", &tree, &[])
        .unwrap()
        .to_string()
}

fn tree(repo: &Repository) -> git2::Tree<'_> {
    repo.head().unwrap().peel_to_tree().unwrap()
}

#[test]
fn nested_config_does_not_discover_or_modify_parent_repo() {
    let temp = tempdir().unwrap();
    let outer = seed(temp.path(), &["contexts.yaml"]);
    let root = temp.path().join("spil.d");
    assert_eq!(head(&root).unwrap(), None);
    fs::create_dir(&root).unwrap();
    assert_eq!(head(&root).unwrap(), None);
    assert!(snapshot(&root, &outer).is_err());
    assert!(!root.join(".git").exists());
    let id = commit(&root, None, &files(&["machines.yaml"]), "Initial").unwrap();
    assert_eq!(head(&root).unwrap(), Some(id));
    assert_eq!(head(temp.path()).unwrap(), Some(outer));
    assert!(!root.join("machines.yaml").exists());
    assert!(!root.join("assets").exists());
}

#[test]
fn reads_only_regular_managed_files_and_replaces_them_from_memory() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let config = [
        "contexts.yaml",
        "pages/sub/a.yml",
        "buttons/a.json",
        "profiles/a.yaml",
        "connectors/home/ha.yml",
        "machines.yaml",
        "app-aliases.yaml",
        "assets.lock.yaml",
    ];
    let other = [
        "README",
        "soundboard.json",
        "custom.yaml",
        "buttons/notes.md",
        "old/a.yml",
        "assets/logo.png",
        "pages/.hidden/secret.json",
        "connectors/.private/token.json",
    ];
    let first = seed(root, &[config.as_slice(), &other].concat());
    assert_eq!(snapshot(root, &first).unwrap(), files(&config));
    assert_eq!(parent(root, &first).unwrap(), None);
    for bad in ["HEAD", "HEAD:contexts.yaml", &first[..8]] {
        assert!(snapshot(root, bad).is_err());
        assert!(parent(root, bad).is_err());
    }
    fs::write(root.join("README"), "unstaged").unwrap();
    fs::write(root.join("contexts.yaml"), "on disk").unwrap();
    fs::write(root.join("hub.key"), "private").unwrap();
    fs::write(root.join("buttons/extra.json"), "not requested").unwrap();
    let next = files(&[
        "contexts.yaml",
        "pages/new/a.json",
        "connectors/notify.yaml",
    ]);
    let id = commit(root, Some(&first), &next, "Edit pages").unwrap();
    assert_ne!(id, first);
    assert_eq!(head(root).unwrap().as_deref(), Some(id.as_str()));
    assert_eq!(parent(root, &id).unwrap(), Some(first.clone()));
    assert_eq!(snapshot(root, &first).unwrap(), files(&config));
    assert_eq!(snapshot(root, &id).unwrap(), next);
    let repo = Repository::open(root).unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.message().unwrap(), "Edit pages");
    let tree = head.tree().unwrap();
    for p in other {
        let entry = tree.get_path(Path::new(p)).unwrap();
        assert_eq!(repo.find_blob(entry.id()).unwrap().content(), p.as_bytes());
    }
    assert!(tree.get_name("hub.key").is_none());
    assert_eq!(repo.index().unwrap().write_tree().unwrap(), tree.id());
    assert_eq!(fs::read(root.join("contexts.yaml")).unwrap(), b"on disk");
    assert!(root.join("pages/sub/a.yml").exists());
    assert!(!root.join("pages/new/a.json").exists());
}

#[test]
fn unborn_and_stale_heads() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    Repository::init(root).unwrap();
    assert_eq!(head(root).unwrap(), None);
    let id = commit(root, None, &Files::new(), "first").unwrap();
    assert!(Oid::from_str(&id).is_ok());
    assert_eq!(parent(root, &id).unwrap(), None);
    let next = commit(root, Some(&id), &Files::new(), "again").unwrap();
    for base in [None, Some(id.as_str())] {
        assert!(matches!(
            commit(root, base, &Files::new(), "stale"),
            Err(Error::Stale)
        ));
    }
    assert_eq!(head(root).unwrap(), Some(next));
}

#[test]
fn refuses_staged_work_without_modifying_index_or_head() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let id = seed(root, &["README"]);
    let repo = Repository::open(root).unwrap();
    let mut index = repo.index().unwrap();
    index.remove_path(Path::new("README")).unwrap();
    index.write().unwrap();
    let before = fs::read(root.join(".git/index")).unwrap();
    assert!(matches!(
        commit(root, Some(&id), &Files::new(), "edit"),
        Err(Error::DirtyIndex)
    ));
    assert_eq!(head(root).unwrap(), Some(id));
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
}

#[test]
fn refuses_unmanaged_inputs_and_paths_that_would_displace_unrelated_entries() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let id = seed(root, &["buttons/notes", "pages/a.yaml/notes.txt"]);
    for bad in [
        "secrets.json",
        "assets/icon.png",
        "buttons/../secret.json",
        "pages//x.yaml",
        "profiles/.git/config.yml",
        "buttons/..\\secret.json",
        "buttons/notes/a.yml",
        "pages/a.yaml",
    ] {
        assert!(
            commit(root, Some(&id), &files(&[bad]), "bad").is_err(),
            "{bad}"
        );
        assert_eq!(head(root).unwrap().as_deref(), Some(id.as_str()));
    }
}

#[test]
fn vendors_only_authored_media_and_verified_canonical_blobs() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let store = Store::open(root).unwrap();
    let hex = store.put(b"blob").unwrap().hex();
    let path = format!("assets/.store/sha256/{}/{hex}", &hex[..2]);
    fs::create_dir(root.join("assets/icons")).unwrap();
    fs::write(root.join("assets/icons/a.png"), b"a").unwrap();
    fs::write(root.join("assets/private.key"), b"secret").unwrap();
    fs::write(root.join("assets/.store/sha256/temp"), b"temp").unwrap();
    let id = commit(root, None, &files(&["assets.lock.yaml"]), "vendor").unwrap();
    assert!(!id.is_empty());
    let repo = Repository::open(root).unwrap();
    let current = tree(&repo);
    assert_eq!(repo.index().unwrap().len(), 3);
    let entry = current.get_path(Path::new(&path)).unwrap();
    assert_eq!(repo.find_blob(entry.id()).unwrap().content(), b"blob");
    assert_eq!(snapshot(root, &id).unwrap(), files(&["assets.lock.yaml"]));
    fs::write(root.join("assets/icons/a.png"), b"b").unwrap();
    let next = commit(root, Some(&id), &Files::new(), "update").unwrap();
    let entry = tree(&repo)
        .get_path(Path::new("assets/icons/a.png"))
        .unwrap();
    assert_eq!(repo.find_blob(entry.id()).unwrap().content(), b"b");
    fs::write(root.join(path), b"oops").unwrap();
    assert!(matches!(
        commit(root, Some(&next), &Files::new(), "bad"),
        Err(Error::InvalidAsset(_))
    ));
    assert_eq!(head(root).unwrap(), Some(next));
}

#[test]
fn refuses_gitdir_redirection() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("spil.d");
    seed(temp.path(), &["machines.yaml"]);
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".git"), b"gitdir: ../.git\n").unwrap();
    assert!(head(&root).is_err());
    assert!(commit(&root, None, &Files::new(), "edit").is_err());
}

#[test]
fn never_initializes_inside_an_existing_bare_repository() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    Repository::init_bare(root).unwrap();
    assert!(commit(root, None, &Files::new(), "edit").is_err());
    assert!(!root.join(".git").exists());
}

#[cfg(unix)]
#[test]
fn refuses_redirected_branch_storage() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("spil.d");
    let other = temp.path().join("outside");
    fs::create_dir(&other).unwrap();
    Repository::init(&root).unwrap();
    fs::remove_dir(root.join(".git/refs/heads")).unwrap();
    std::os::unix::fs::symlink(&other, root.join(".git/refs/heads")).unwrap();
    assert!(commit(&root, None, &Files::new(), "edit").is_err());
    assert_eq!(fs::read_dir(other).unwrap().count(), 0);
}

#[test]
fn bounds_imported_configuration_before_loading_blob_contents() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let repo = Repository::init(root).unwrap();
    let large = repo.blob(&vec![0; 1024 * 1024 + 1]).unwrap();
    let mut builder = repo.treebuilder(None).unwrap();
    builder.insert("contexts.yaml", large, 0o100644).unwrap();
    let tree = repo.find_tree(builder.write().unwrap()).unwrap();
    let sig = Signature::now("Test", "test@example.org").unwrap();
    let id = repo
        .commit(Some("HEAD"), &sig, &sig, "large", &tree, &[])
        .unwrap();
    assert!(snapshot(root, &id.to_string()).is_err());
    assert!(parent(root, &id.to_string()).unwrap().is_none());
}

#[test]
fn failed_ref_update_leaves_the_index_clean() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let id = seed(root, &["contexts.yaml"]);
    let repo = Repository::open(root).unwrap();
    let mut tx = repo.transaction().unwrap();
    tx.lock_ref(repo.head().unwrap().name().unwrap()).unwrap();
    assert!(commit(root, Some(&id), &Files::new(), "edit").is_err());
    drop(tx);
    assert_eq!(head(root).unwrap().as_deref(), Some(id.as_str()));
    assert!(commit(root, Some(&id), &Files::new(), "retry").is_ok());
}

#[cfg(unix)]
#[test]
fn excludes_tracked_symlinks_from_snapshots() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("buttons")).unwrap();
    std::os::unix::fs::symlink("../hub.key", root.join("buttons/leak.yml")).unwrap();
    let repo = Repository::init(root).unwrap();
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("buttons/leak.yml")).unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let sig = Signature::now("Test", "test@example.org").unwrap();
    let id = repo
        .commit(Some("HEAD"), &sig, &sig, "link", &tree, &[])
        .unwrap();
    assert_eq!(head(root).unwrap(), Some(id.to_string()));
    assert!(snapshot(root, &id.to_string()).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn ignores_links_to_secrets_and_never_runs_hooks() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = tempdir().unwrap();
    let root = temp.path().join("spil.d");
    fs::create_dir_all(root.join("assets")).unwrap();
    fs::write(temp.path().join("secret.png"), b"secret").unwrap();
    symlink(temp.path(), root.join("assets/icons")).unwrap();
    symlink(temp.path().join("secret.png"), root.join("assets/a.png")).unwrap();
    let repo = Repository::init(&root).unwrap();
    let hook = root.join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\ntouch ran-hook\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let id = commit(&root, None, &Files::new(), "edit").unwrap();
    assert!(!id.is_empty());
    assert!(!root.join("ran-hook").exists());
    assert!(tree(&repo).is_empty());
    symlink(root.join(".git"), temp.path().join(".git")).unwrap();
    assert!(head(temp.path()).is_err());
}
