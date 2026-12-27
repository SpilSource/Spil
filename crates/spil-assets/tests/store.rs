#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::sync::{Arc, Barrier};
use std::thread;

use spil_assets::{Error, Store, hash};
use spil_model::asset::{AssetHash, AssetLockEntry, AssetLockFile, MediaType};
use tempfile::tempdir;

const LOCK: &str = "assets.lock.yaml";

fn blob(id: AssetHash) -> std::path::PathBuf {
    let hex = id.hex();
    std::path::Path::new("assets/.store/sha256")
        .join(&hex[..2])
        .join(hex)
}

#[test]
fn hashes_the_exact_bytes() {
    assert_eq!(
        hash(b"test").to_string(),
        "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
    );
}

#[test]
fn creates_and_reopens_a_repo() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("new/spil.d");
    for _ in 0..2 {
        Store::open(&root).unwrap();
        assert!(root.join("assets/.store/sha256").is_dir());
    }
}

#[test]
fn sources_are_bounded_regular_files() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("assets/icons/folder.png")).unwrap();
    fs::write(root.join("assets/icons/a.png"), b"a\0bc").unwrap();
    let store = Store::open(root).unwrap();
    let path = "assets/icons/a.png".parse().unwrap();
    assert!(matches!(
        store.source(&path, 3),
        Err(Error::TooLarge { limit: 3 })
    ));
    assert_eq!(store.source(&path, 4).unwrap(), b"a\0bc");
    assert!(
        store
            .source(&"assets/icons/folder.png".parse().unwrap(), 10)
            .is_err()
    );
    assert!(
        store
            .source(&"assets/missing.png".parse().unwrap(), 10)
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_at_every_store_level() {
    for link in [
        "spil.d",
        "spil.d/assets",
        "spil.d/assets/.store",
        "spil.d/assets/.store/sha256",
    ] {
        let tmp = tempdir().unwrap();
        let target = tmp.path().join("target");
        fs::create_dir(&target).unwrap();
        let path = tmp.path().join(link);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(&target, path).unwrap();
        assert!(Store::open(&tmp.path().join("spil.d")).is_err(), "{link}");
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    }
}

#[cfg(unix)]
#[test]
fn rejects_even_in_tree_source_links() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("assets/icons")).unwrap();
    fs::write(root.join("assets/icons/a.png"), b"icon").unwrap();
    symlink("icons", root.join("assets/alias")).unwrap();
    symlink("a.png", root.join("assets/icons/b.png")).unwrap();
    let store = Store::open(root).unwrap();
    for path in ["assets/alias/a.png", "assets/icons/b.png"] {
        assert!(store.source(&path.parse().unwrap(), 4).is_err(), "{path}");
    }
}

#[test]
fn blobs_survive_reopening_and_repeated_put() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let bytes = b"hello\0world";
    let id = store.put(bytes).unwrap();
    assert_eq!(id, hash(bytes));
    let path = tmp.path().join(blob(id));
    assert!(path.is_file());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(store.put(bytes).unwrap(), id);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    assert_eq!(Store::open(tmp.path()).unwrap().read(id).unwrap(), bytes);
}

#[test]
fn verifies_even_preexisting_blobs_and_can_repair_corruption() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let id = hash(b"good");
    let path = tmp.path().join(blob(id));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"evil").unwrap();
    assert!(
        matches!(store.read(id), Err(Error::HashMismatch { expected, actual })
        if expected == id && actual == hash(b"evil"))
    );
    assert_eq!(store.put(b"good").unwrap(), id);
    assert_eq!(store.read(id).unwrap(), b"good");
    assert!(store.read(hash(b"absent")).is_err());
}

#[test]
fn bounds_imported_and_new_blobs() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let bytes = vec![0; 10 * 1024 * 1024 + 1];
    let id = hash(&bytes);
    let path = tmp.path().join(blob(id));
    assert!(matches!(store.put(&bytes), Err(Error::TooLarge { .. })));
    assert!(!path.exists());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    assert!(matches!(store.read(id), Err(Error::TooLarge { .. })));
}

#[cfg(unix)]
#[test]
fn blob_reads_refuse_links_and_writes_never_modify_link_targets() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let target = tmp.path().join("elsewhere");
    let id = hash(b"x");
    let path = tmp.path().join(blob(id));
    let shard = path.parent().unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(target.join(id.hex()), b"x").unwrap();
    symlink(&target, shard).unwrap();
    assert!(store.read(id).is_err());
    assert!(store.put(b"x").is_err());
    fs::remove_file(shard).unwrap();
    fs::create_dir(shard).unwrap();
    let file = target.join(id.hex());
    symlink(&file, &path).unwrap();
    assert!(store.read(id).is_err());
    fs::write(&file, b"unrelated").unwrap();
    store.put(b"x").unwrap();
    assert_eq!(fs::read(file).unwrap(), b"unrelated");
    assert_eq!(store.read(id).unwrap(), b"x");
}

fn lockfile() -> AssetLockFile {
    let entry = AssetLockEntry {
        sha256: hash(b"png"),
        size: 3,
        media_type: MediaType::Png,
        fetched_at: None,
        etag: None,
    };
    AssetLockFile {
        version: 1,
        entries: [("path:assets/a.png".parse().unwrap(), entry)].into(),
    }
}

#[test]
fn missing_lock_defaults_to_empty_v1_without_creating_a_file() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let lock = store.load_lock().unwrap();
    assert_eq!(lock.version, 1);
    assert!(lock.entries.is_empty());
    assert!(!tmp.path().join(LOCK).exists());
}

#[test]
fn lock_round_trips_with_header_and_replaces_the_file_atomically() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let path = tmp.path().join(LOCK);
    let old = tmp.path().join("previous");
    fs::write(&path, b"old").unwrap();
    fs::hard_link(&path, &old).unwrap();
    let lock = lockfile();
    store.save_lock(&lock).unwrap();
    let yaml = fs::read_to_string(&path).unwrap();
    assert!(
        yaml.starts_with("# yaml-language-server: $schema=../schemas/assets.lock.schema.json\n")
    );
    assert_eq!(fs::read(old).unwrap(), b"old");
    assert_eq!(store.load_lock().unwrap(), lock);
    store.save_lock(&lock).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), yaml);
}

#[test]
fn invalid_lock_writes_preserve_previous_bytes_and_rename_failure_cleans_up() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let path = tmp.path().join(LOCK);
    fs::write(&path, b"previous").unwrap();
    assert!(
        store
            .save_lock(&AssetLockFile {
                version: 2,
                ..lockfile()
            })
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"previous");
    fs::remove_file(&path).unwrap();
    fs::create_dir(path).unwrap();
    assert!(store.save_lock(&lockfile()).is_err());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 2);
}

#[test]
fn load_rejects_malformed_and_oversized_locks() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let path = tmp.path().join(LOCK);
    for bad in [
        "",
        "version: 2\nentries: {}",
        "version: 1\nentries: {}\n---\nversion: 1\nentries: {}",
    ] {
        fs::write(&path, bad).unwrap();
        assert!(store.load_lock().is_err(), "{bad}");
    }
    fs::File::create(path)
        .unwrap()
        .set_len(16 * 1024 * 1024 + 1)
        .unwrap();
    assert!(matches!(store.load_lock(), Err(Error::TooLarge { .. })));
}

#[test]
fn lock_rejects_alias_expansion() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let yaml = format!(
        "version: 1\nentries:\n  path:assets/a.png: &a\n    sha256: {}\n    size: 1\n    media_type: png\n  path:assets/b.png: *a\n",
        hash(b"x")
    );
    fs::write(tmp.path().join(LOCK), yaml).unwrap();
    assert!(store.load_lock().is_err());
}

#[cfg(unix)]
#[test]
fn lock_links_are_not_followed_even_when_dangling() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let target = tmp.path().join("other");
    symlink(&target, tmp.path().join(LOCK)).unwrap();
    assert!(store.load_lock().is_err());
    let old = b"version: 1\nentries: {}";
    fs::write(&target, old).unwrap();
    assert!(store.load_lock().is_err());
    store.save_lock(&lockfile()).unwrap();
    assert_eq!(fs::read(target).unwrap(), old);
    assert_eq!(store.load_lock().unwrap(), lockfile());
}

#[test]
fn identical_upload_preserves_an_already_verified_blob() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let id = store.put(b"same").unwrap();
    let path = tmp.path().join(blob(id));
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
        .unwrap();
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(store.put(b"same").unwrap(), id);
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), before);
}

#[test]
fn shared_store_publishes_one_complete_blob_under_contention() {
    let tmp = tempdir().unwrap();
    let store = Arc::new(Store::open(tmp.path()).unwrap());
    let bytes = (0..=255).cycle().take(256 * 1024).collect::<Vec<u8>>();
    let id = hash(&bytes);
    let start = Barrier::new(6);
    thread::scope(|scope| {
        for worker in 0..6 {
            let store = Arc::clone(&store);
            let (start, bytes) = (&start, &bytes);
            scope.spawn(move || {
                start.wait();
                assert_eq!(store.put(bytes).unwrap(), id);
                if worker < 4 {
                    for _ in 0..4 {
                        assert_eq!(store.put(bytes).unwrap(), id);
                    }
                } else {
                    for _ in 0..16 {
                        assert!(store.read(id).unwrap() == *bytes);
                    }
                }
            });
        }
    });
    assert_eq!(store.hashes().unwrap(), [id]);
    assert!(store.read(id).unwrap() == bytes);
    let path = tmp.path().join(blob(id));
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn scrub_reports_only_corrupt_or_oversized_blobs_without_mutation() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let healthy = store.put(b"keep").unwrap();
    let bad = store.put(b"broken").unwrap();
    let large = store.put(b"large").unwrap();
    let modified = tmp.path().join(blob(bad));
    fs::write(&modified, b"tampered").unwrap();
    fs::File::create(tmp.path().join(blob(large)))
        .unwrap()
        .set_len(11 * 1024 * 1024)
        .unwrap();
    let mut expected = [bad, large];
    expected.sort();
    assert_eq!(store.scrub().unwrap(), expected);
    assert_eq!(fs::read(modified).unwrap(), b"tampered");
    assert_eq!(store.read(healthy).unwrap(), b"keep");
    assert_eq!(store.hashes().unwrap().len(), 3);
}

#[test]
fn gc_is_sorted_dry_by_default_and_preserves_non_blobs() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let keep = store.put(b"keep").unwrap();
    let mut drop = [store.put(b"a").unwrap(), store.put(b"b").unwrap()];
    drop.sort();
    let dir = tmp.path().join(blob(keep));
    let shard = dir.parent().unwrap();
    let stray = shard.join(hash(b"wrong shard").hex());
    let temp = shard.join(".upload.tmp");
    fs::write(&stray, b"stray").unwrap();
    fs::write(&temp, b"writing").unwrap();
    let roots = BTreeSet::from([keep, hash(b"not present")]);
    assert_eq!(store.gc(&roots, false).unwrap(), drop);
    let mut all = [keep, drop[0], drop[1]];
    all.sort();
    assert_eq!(store.hashes().unwrap(), all);
    assert_eq!(store.gc(&roots, true).unwrap(), drop);
    assert_eq!(store.hashes().unwrap(), [keep]);
    assert_eq!(store.read(keep).unwrap(), b"keep");
    assert!(drop.iter().all(|id| !tmp.path().join(blob(*id)).exists()));
    assert!(stray.exists() && temp.exists());
}

#[cfg(unix)]
#[test]
fn listing_and_gc_never_walk_or_remove_links() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let valid = store.put(b"keep").unwrap();
    let target = tmp.path().join("elsewhere");
    fs::create_dir(&target).unwrap();
    let id = hash(b"x");
    let external = target.join(id.hex());
    fs::write(&external, b"x").unwrap();
    let path = tmp.path().join(blob(id));
    let shard = path.parent().unwrap();
    symlink(&target, shard).unwrap();
    assert_eq!(store.hashes().unwrap(), [valid]);
    assert_eq!(store.gc(&BTreeSet::new(), true).unwrap(), [valid]);
    assert!(external.is_file());
    fs::remove_file(shard).unwrap();
    fs::create_dir(shard).unwrap();
    symlink(&external, &path).unwrap();
    assert!(store.gc(&BTreeSet::new(), true).unwrap().is_empty());
    assert!(path.is_symlink() && external.is_file());
}
