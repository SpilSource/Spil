//! Exercise Linux tool integration on Unix without a live desktop session.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

#[path = "../src/command.rs"]
#[allow(dead_code)]
mod command;
#[path = "../src/voice.rs"]
mod voice;

use spil_audio::Voice as _;
use spil_platform::PlatformError;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use tempfile::tempdir;

fn tool(dir: &std::path::Path, name: &'static str, body: &str) -> Option<command::Tool> {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    command::Tool::find(dir.as_os_str(), name)
}

#[test]
fn duck_only_targets_the_local_voice_stream_and_skips_recycled_ids() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let snapshot = root.join("pw-dump.json");
    let level = root.join("wpctl.level");
    let graph = |serial: u32| {
        fs::write(&snapshot, format!(r#"[
        {{"id":2,"info":{{"props":{{"node.name":"spil-voice","media.class":"Audio/Source","object.serial":5}}}}}},
        {{"id":3,"info":{{"props":{{"node.name":"spil-voice","media.class":"Stream/Input/Audio","object.serial":{serial}}}}}}}
    ]"#)).unwrap()
    };
    graph(8);
    fs::write(&level, "0.8").unwrap();
    let voice = voice::Voice {
        dump: tool(root, "pw-dump", r#"cat "$0.json""#),
        mixer: tool(
            root,
            "wpctl",
            r#"
            [ "$2" = 3 ] || exit 1
            case "$1" in
                get-volume) echo "Volume: $(cat "$0.level")" ;;
                set-volume) printf %s "$3" > "$0.level" ;;
                *) exit 1 ;;
            esac"#,
        ),
    };
    let volume = || fs::read_to_string(&level).unwrap();
    let failed = voice.duck("spil-soundboard", &mut || {
        assert_eq!(volume(), "0.2");
        Err(PlatformError::Unavailable("canceled".into()))
    });
    assert_eq!(failed.unwrap_err().to_string(), "unavailable: canceled");
    assert_eq!(volume(), "0.8");
    let removed = voice.duck("spil-soundboard", &mut || {
        graph(9);
        fs::write(&level, "0.1").unwrap();
        Ok(())
    });
    assert!(removed.is_err());
    assert_eq!(volume(), "0.1");
}
