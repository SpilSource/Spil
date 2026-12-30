use super::*;
use clap::Parser;
use std::fs;

const SOURCE: &str = "github:studio/decks@main#desk";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[derive(Parser)]
enum Cli {
    Templates(Templates),
}

fn parse(args: &[&str]) -> clap::error::Result<Command> {
    let Cli::Templates(args) = Cli::try_parse_from(["spil", "templates"].iter().chain(args))?;
    Ok(args.command)
}

#[test]
fn plan_and_apply_require_reviewed_identity_and_apply_requires_review() {
    assert!(parse(&["inspect", SOURCE]).is_ok());
    for action in ["plan", "apply"] {
        let mut args = vec![action, SOURCE, "--name", "desk", "--commit", COMMIT];
        if action == "apply" {
            args.extend(["--base", "initial", "--token", "review"]);
        }
        assert!(parse(&args).is_ok(), "{action}");
        for i in (1..args.len()).step_by(2) {
            let mut missing = args.clone();
            missing.drain(if i == 1 { 1..2 } else { i - 1..i + 1 });
            assert!(parse(&missing).is_err(), "{missing:?}");
            let mut empty = args.clone();
            empty[i] = " ";
            assert!(parse(&empty).is_err(), "{empty:?}");
        }
        args.extend(["--approve", "all"]);
        assert!(parse(&args).is_err());
    }
}

#[test]
fn plan_defaults_to_linked_and_reads_typed_inputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("inputs.json");
    let values = serde_json::json!({"gain": 4.5, "mute": false, "scene": "Desk"});
    fs::write(&path, values.to_string())?;
    let args = [
        "plan",
        SOURCE,
        "--name",
        "desk",
        "--commit",
        COMMIT,
        "--inputs",
        path.to_str().unwrap(),
    ];
    let request = || match parse(&args)? {
        Command::Plan(selection) => selection.request("current".into()),
        _ => unreachable!(),
    };
    let plan = request()?;
    assert!(matches!(plan.mode, TemplateMode::Linked));
    assert_eq!(plan.base, "current");
    assert_eq!(serde_json::to_value(plan.inputs)?, values);
    for bad in ["null", "[]", "{"] {
        fs::write(&path, bad)?;
        assert!(request().is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn apply_preserves_review_and_only_explicit_approvals() -> Result<()> {
    let args = [
        "apply", SOURCE, "--name", "desk", "--commit", COMMIT, "--mode", "ejected", "--base",
        "reviewed", "--token", "checked",
    ];
    let approval = |args: &[&str]| match parse(args)? {
        Command::Apply(apply) => apply.approval(),
        _ => unreachable!(),
    };
    let detached = approval(&args)?;
    assert!(matches!(detached.request.mode, TemplateMode::Ejected));
    assert!(detached.approved.is_empty());
    assert!(detached.request.inputs.is_empty());
    let mut args = args.to_vec();
    args.extend(["--approve", "0", "--approve", "3"]);
    let approved = approval(&args)?;
    assert_eq!(approved.approved, [0, 3]);
    assert_eq!(approved.token, "checked");
    assert_eq!(approved.request.base, "reviewed");
    assert_eq!(approved.request.source, SOURCE);
    assert_eq!(approved.request.name, "desk");
    assert_eq!(approved.request.commit, COMMIT);
    args.extend(["--approve", "0"]);
    assert!(approval(&args).is_err());
    Ok(())
}

#[test]
fn eject_uses_saved_identity_and_inputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("saved.json");
    fs::write(&path, r#"{"scene":"Original"}"#)?;
    let Command::Plan(selection) = parse(&[
        "plan",
        SOURCE,
        "--name",
        "desk",
        "--commit",
        COMMIT,
        "--mode",
        "eject",
        "--inputs",
        path.to_str().unwrap(),
    ])?
    else {
        unreachable!()
    };
    let request = selection.request("saved".into())?;
    assert!(matches!(request.mode, TemplateMode::Eject));
    assert_eq!(request.inputs["scene"], "Original");
    assert_eq!(request.source, SOURCE);
    assert_eq!(request.commit, COMMIT);
    assert_eq!(request.name, "desk");
    Ok(())
}

fn files() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("template.yaml".into(), "name: desk\n".into()),
        ("buttons/mic.mute.yaml".into(), "id: mic.mute\n".into()),
        ("buttons/camera.yaml".into(), "id: camera\n".into()),
        ("pages/main.yaml".into(), "id: main\n".into()),
        ("profiles/desk.yaml".into(), "id: desk\n".into()),
    ])
}

#[test]
fn export_creates_new_tree_only() -> Result<()> {
    let parent = tempfile::tempdir()?;
    let out = parent.path().join("desk");
    let files = files();
    write_export(&out, &files)?;
    for (name, value) in &files {
        assert_eq!(&fs::read_to_string(out.join(name))?, value);
    }
    fs::write(out.join("template.yaml"), "edited")?;
    assert!(write_export(&out, &files).is_err());
    assert_eq!(fs::read_to_string(out.join("template.yaml"))?, "edited");
    let empty = parent.path().join("empty");
    fs::create_dir(&empty)?;
    assert!(write_export(&empty, &files).is_err());
    assert_eq!(fs::read_dir(empty)?.count(), 0);
    Ok(())
}

#[test]
fn export_rejects_all_unmanaged_paths_before_writing() -> Result<()> {
    let parent = tempfile::tempdir()?;
    let out = parent.path().join("desk");
    let outside = parent.path().join("outside.yaml");
    for key in [
        "../outside.yaml",
        &outside.to_string_lossy(),
        "buttons/../../outside.yaml",
        r"buttons/..\outside.yaml",
        "buttons//nested.yaml",
        "buttons/./nested.yaml",
        "buttons/other/file.yaml",
        "buttons/x.yaml:stream",
        "buttons/con.yaml",
        "buttons/.hidden.yaml",
        "buttons/script.sh",
        ".git/config",
        "private.yaml",
        "connectors/network.yaml",
    ] {
        let mut files = files();
        files.insert(key.into(), "bad".into());
        assert!(write_export(&out, &files).is_err(), "{key}");
        assert!(!out.exists(), "{key}");
        assert!(!outside.exists(), "{key}");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn export_does_not_follow_destination_link() -> Result<()> {
    let parent = tempfile::tempdir()?;
    let link = parent.path().join("link");
    std::os::unix::fs::symlink(parent.path(), &link)?;
    assert!(write_export(&link, &files()).is_err());
    assert_eq!(fs::read_dir(parent.path())?.count(), 1);
    Ok(())
}
