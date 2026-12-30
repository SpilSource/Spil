#![allow(clippy::unwrap_used)]

use git2::{Oid, Repository, Signature};

use super::{SourceError, pack, reference::parse, tree, wire};

#[test]
fn splits_selectors_after_the_authority_only() {
    let github = parse("github:sam/deck@release/v1#packs/studio").unwrap();
    assert_eq!(github.host, "github.com");
    assert_eq!(github.path, "/sam/deck.git");
    assert_eq!(github.revision, Some("release/v1"));
    assert_eq!(github.subpath, Some("packs/studio"));
    let https = parse("https://git.example.org:8443/group/r.git#demo").unwrap();
    assert_eq!(https.port, 8443);
    assert_eq!(https.user, None);
    assert_eq!(https.revision, None);
    let ssh = parse("ssh://deploy@git.example.org:2222/srv/r@v2.1").unwrap();
    assert_eq!(ssh.user, Some("deploy"));
    assert_eq!(ssh.path, "/srv/r");
    assert_eq!(ssh.port, 2222);
    assert_eq!(ssh.revision, Some("v2.1"));
    let scp =
        parse("git@git.example.org:sam/r.git@0123456789abcdef0123456789abcdef01234567").unwrap();
    assert_eq!(scp.user, Some("git"));
    assert_eq!(scp.path, "sam/r.git");
    assert_eq!(scp.revision.unwrap().len(), 40);
}

#[test]
fn rejects_credentials_local_paths_options_and_git_expressions() {
    for bad in [
        "",
        "file:///repo",
        "/repo",
        "./repo",
        "C:\\repo",
        "git://git.example.org/repo",
        "http://git.example.org/repo",
        "ext::command",
        "--upload-pack=bad",
        "https://alice:private@git.example.org/x",
        "https://git.example.org/x?token=private",
        "ssh://-oProxyCommand=x@git.example.org/repo",
        "git@-example.com:repo",
        "ssh://git@git.example.org:0/r",
        "git@git.example.org:-o",
        "ssh://git.example.org/r'evil",
        "https://127.0.0.1/x",
        "https://localhost/r",
        "https://git.example.org/a/../b",
        "github:sam",
        "github:sam/r/extra",
        "github:sam/r@",
        "github:sam/r@-x",
        "github:sam/r@refs/remotes/origin/main",
        "github:sam/r@main:else",
        "github:sam/r@main^",
        "github:sam/r@main~2",
        "github:sam/r@x@v",
        "github:sam/r@x.lock",
        "github:sam/r@x\n",
        "github:sam/r#",
        "github:sam/r#../x",
        "github:sam/r#%2e%2e",
        "github:sam/r#/tmp",
        "github:sam/r#x//y",
        "github:sam/r#x\\y",
        "github:sam/r#.git",
        "github:sam/r#x#y",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

fn repo() -> (tempfile::TempDir, Repository) {
    let tmp = tempfile::tempdir().unwrap();
    let repo = Repository::init_bare(tmp.path()).unwrap();
    (tmp, repo)
}

fn dir(repo: &Repository, entries: &[(&str, Oid, i32)]) -> Oid {
    let mut builder = repo.treebuilder(None).unwrap();
    for &(name, oid, mode) in entries {
        builder.insert(name, oid, mode).unwrap();
    }
    builder.write().unwrap()
}

fn commit(repo: &Repository, root: Oid) -> Oid {
    let sig = Signature::now("test", "test@example.org").unwrap();
    let tree = repo.find_tree(root).unwrap();
    repo.commit(None, &sig, &sig, "fixture", &tree, &[])
        .unwrap()
}

#[test]
fn reads_only_direct_yaml_blobs_and_pins_the_peeled_commit() {
    let (_tmp, repo) = repo();
    let data = repo.blob(b"label: Test\n").unwrap();
    let other = repo.blob(b"unrelated").unwrap();
    let nested = dir(&repo, &[("hidden.yaml", other, 0o100644)]);
    let buttons = dir(
        &repo,
        &[
            ("one.yaml", data, 0o100644),
            ("run.sh", other, 0o100755),
            ("nested", nested, 0o040000),
        ],
    );
    let deck = dir(
        &repo,
        &[
            ("template.yaml", data, 0o100644),
            ("contexts.yaml", data, 0o100644),
            ("buttons", buttons, 0o040000),
            ("profiles", buttons, 0o040000),
            ("pages", buttons, 0o040000),
            ("machines.yaml", other, 0o100644),
            (".gitmodules", other, 0o100644),
        ],
    );
    let root = dir(
        &repo,
        &[("deck", deck, 0o040000), ("template.yaml", other, 0o100644)],
    );
    let id = commit(&repo, root);
    let sig = Signature::now("test", "test@example.org").unwrap();
    let tag = repo
        .tag_annotation_create("v1", &repo.find_object(id, None).unwrap(), &sig, "tag")
        .unwrap();
    let source = tree::read(&repo, tag, Some("deck")).unwrap();
    assert_eq!(source.commit, id.to_string());
    assert_eq!(
        source.files.keys().collect::<Vec<_>>(),
        [
            "buttons/one.yaml",
            "contexts.yaml",
            "pages/one.yaml",
            "profiles/one.yaml",
            "template.yaml"
        ]
    );
    assert!(source.files.values().all(|bytes| bytes == b"label: Test\n"));
    assert_eq!(
        tree::read(&repo, id, Some("missing")).unwrap_err(),
        SourceError::MissingSubpath
    );
    assert_eq!(
        tree::read(&repo, id, Some("deck/buttons")).unwrap_err(),
        SourceError::MissingManifest
    );
}

#[test]
fn refuses_links_gitlinks_and_oversized_data() {
    let (_tmp, repo) = repo();
    let target = repo.blob(b"../../secrets").unwrap();
    let other = commit(&repo, dir(&repo, &[]));
    for (oid, mode) in [(target, 0o120000), (other, 0o160000)] {
        let links = dir(&repo, &[("link.yaml", oid, mode)]);
        let id = commit(
            &repo,
            dir(
                &repo,
                &[
                    ("template.yaml", target, 0o100644),
                    ("buttons", links, 0o040000),
                    ("link", oid, mode),
                ],
            ),
        );
        for path in [None, Some("link")] {
            assert_eq!(
                tree::read(&repo, id, path).unwrap_err(),
                SourceError::UnsafeEntry
            );
        }
    }
    let huge = repo.blob(&vec![0; 1024 * 1024 + 1]).unwrap();
    let id = commit(&repo, dir(&repo, &[("template.yaml", huge, 0o100644)]));
    assert_eq!(tree::read(&repo, id, None).unwrap_err(), SourceError::Limit);
}

#[tokio::test]
async fn selects_only_exact_refs_or_a_full_id() {
    let head = "1234567890abcdef1234567890abcdef12345678";
    let tag = "abcdef1234567890abcdef1234567890abcdef12";
    let mut refs = String::new();
    for line in [
        format!("{head} HEAD\0multi_ack shallow ofs-delta no-progress\n"),
        format!("{head} refs/heads/stable\n"),
        format!("{tag} refs/tags/stable\n"),
        format!("{tag} refs/tags/v1\n"),
        format!("{head} refs/heads/topic/x\n"),
    ] {
        refs.push_str(&format!("{:04x}{line}", line.len() + 4));
    }
    refs.push_str("0000");
    for (revision, expected) in [
        (None, head),
        (Some("v1"), tag),
        (Some("topic/x"), head),
        (Some(tag), tag),
    ] {
        assert_eq!(
            wire::select(refs.as_bytes(), revision)
                .await
                .unwrap()
                .to_string(),
            expected
        );
    }
    assert_eq!(
        wire::select(refs.as_bytes(), Some("stable"))
            .await
            .unwrap_err(),
        SourceError::AmbiguousRevision
    );
    assert_eq!(
        wire::select(refs.as_bytes(), Some("topic"))
            .await
            .unwrap_err(),
        SourceError::MissingRevision
    );
    assert!(wire::select(&b"ffffshort"[..], None).await.is_err());
}

#[test]
fn imports_a_real_pack_without_checkout_and_rejects_corruption_or_wrong_pin() {
    let (_tmp, repo) = repo();
    let data = repo.blob(b"name: demo\n").unwrap();
    let root = dir(&repo, &[("template.yaml", data, 0o100644)]);
    let id = commit(&repo, root);
    let mut builder = repo.packbuilder().unwrap();
    builder.insert_commit(id).unwrap();
    let mut bytes = git2::Buf::new();
    builder.write_buf(&mut bytes).unwrap();
    let mut body = format!("0034shallow {id}00000008NAK\n").into_bytes();
    body.extend_from_slice(&bytes);
    let mut bytes = wire::response(&body).unwrap().to_vec();
    let source = pack::read(&bytes, id, None).unwrap();
    assert_eq!(source.files["template.yaml"], b"name: demo\n");
    assert!(pack::read(&bytes, root, None).is_err());
    bytes.pop();
    assert!(pack::read(&bytes, id, None).is_err());
    bytes[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        pack::read(&bytes, id, None).unwrap_err(),
        SourceError::Limit
    );
}

#[tokio::test]
async fn shallow_request_round_trips_with_git_upload_pack() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let (tmp, repo) = repo();
    let data = repo.blob(b"name: actual\n").unwrap();
    let root = dir(&repo, &[("template.yaml", data, 0o100644)]);
    let id = commit(&repo, root);
    repo.reference("refs/heads/main", id, true, "fixture")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();
    let command = || {
        let mut git = Command::new("git");
        git.args(["upload-pack", "--stateless-rpc"])
            .env_remove("GIT_PROTOCOL");
        git
    };
    let refs = command()
        .arg("--advertise-refs")
        .arg(tmp.path())
        .output()
        .unwrap();
    let selected = wire::select(&refs.stdout[..], None).await.unwrap();
    assert_eq!(selected, id);
    let mut child = command()
        .arg(tmp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(wire::request(id).as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let source = pack::read(wire::response(&output.stdout).unwrap(), selected, None).unwrap();
    assert_eq!(source.files["template.yaml"], b"name: actual\n");
}
