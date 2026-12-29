use std::fs;

use clap::Parser;

use super::*;

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    shortcuts: Shortcuts,
}

fn example(platform: &str) -> Shortcuts {
    let path = match platform {
        "windows" => r"C:\Program Files\Spil\spil-agent.exe",
        _ => "/home/sam/.local/Spil Apps/spil-agent",
    };
    Cli::try_parse_from([
        "shortcuts",
        platform,
        "--profile",
        "desk-1",
        "--button",
        "tpl.studio.desk_light",
        "--title",
        "Desk light",
        "--hotkey",
        "Ctrl+Alt+L",
        "--agent",
        path,
    ])
    .unwrap()
    .shortcuts
}

#[test]
fn walker_and_both_hyprland_formats_launch_the_same_press() {
    let root = tempfile::tempdir().unwrap();
    let dir = example("hyprland").generate(root.path()).unwrap();
    assert_eq!(dir, root.path().join("spil-desk-light"));
    let read =
        |extension| fs::read_to_string(dir.join(format!("spil-desk-light.{extension}"))).unwrap();
    let press = "press --profile desk-1 --button tpl.studio.desk_light";
    let command = format!("'/home/sam/.local/Spil Apps/spil-agent' {press}");
    assert_eq!(
        read("conf"),
        format!("bind = CTRL ALT, L, exec, {command}\n")
    );
    assert_eq!(
        read("lua"),
        format!("hl.bind(\"CTRL + ALT + L\", hl.dsp.exec_cmd(\"{command}\"))\n")
    );
    assert_eq!(
        read("desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Spil - Desk light\n\
             Exec=\"/home/sam/.local/Spil Apps/spil-agent\" {press}\nTerminal=false\n"
        )
    );
}

#[test]
fn windows_installer_uses_a_direct_link_with_separate_arguments() {
    let root = tempfile::tempdir().unwrap();
    let dir = example("windows").generate(root.path()).unwrap();
    assert_eq!(dir, root.path().join("spil-desk-light"));
    let script = fs::read_to_string(dir.join("install.ps1")).unwrap();
    for required in [
        "GetFolderPath('Programs')",
        "'Spil - Desk light.lnk'",
        "Test-Path -LiteralPath $path",
        r"$agent = 'C:\Program Files\Spil\spil-agent.exe'",
        "$link.TargetPath = $agent",
        "$link.Arguments = 'press --profile desk-1 --button tpl.studio.desk_light'",
        "$link.Hotkey = 'CTRL+ALT+L'",
        "$link.Save()",
    ] {
        assert!(script.contains(required), "missing {required}");
    }
}

#[test]
fn existing_output_is_never_reused() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("spil-desk-light");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("install.ps1");
    fs::write(&path, "mine").unwrap();
    assert!(example("windows").generate(root.path()).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "mine");
}

fn rejected(args: Shortcuts) {
    let root = tempfile::tempdir().unwrap();
    assert!(args.generate(root.path()).is_err(), "accepted {args:?}");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn invalid_identifiers_and_injection_attempts_leave_no_files() {
    for platform in ["hyprland", "windows"] {
        for id in [
            "",
            "-o",
            "a..b",
            "a.-b",
            "A",
            "a b",
            "a;id",
            "a'|x",
            "a\nb",
            "%f",
            &"a".repeat(129),
        ] {
            rejected(Shortcuts {
                profile: id.into(),
                ..example(platform)
            });
            rejected(Shortcuts {
                button: id.into(),
                ..example(platform)
            });
        }
        for title in [
            "",
            " ",
            " padded",
            "../x",
            "a\nExec=x",
            "a\\b",
            "a' ; $x",
            "a\u{202e}",
            &"a".repeat(65),
        ] {
            rejected(Shortcuts {
                title: title.into(),
                ..example(platform)
            });
        }
        for hotkey in [
            "L",
            "Ctrl+Alt+",
            "Ctrl+Alt+F13",
            "Ctrl+Alt+LL",
            "Alt+Alt+L",
            "Ctrl+Alt+A,exec,b",
            "Ctrl+Alt+A\n",
        ] {
            rejected(Shortcuts {
                hotkey: hotkey.into(),
                ..example(platform)
            });
        }
    }
    rejected(Shortcuts {
        hotkey: "Super+L".into(),
        ..example("windows")
    });
}

#[test]
fn executable_must_be_an_absolute_literal_agent_path_for_the_target() {
    for path in [
        "spil-agent",
        "/bin/sh",
        "/../spil-agent",
        "/$(id)/spil-agent",
        "/a%F/spil-agent",
        "/a#b/spil-agent",
        "/a,b/spil-agent",
        "/a\"b/spil-agent",
        "/a'b/spil-agent",
        "/a\nb/spil-agent",
    ] {
        rejected(Shortcuts {
            agent: path.into(),
            ..example("hyprland")
        });
    }
    for path in [
        "spil-agent.exe",
        r"C:spil-agent.exe",
        r"\\server\share\spil-agent.exe",
        r"C:\..\spil-agent.exe",
        r"C:\x' ; echo 'x\spil-agent.exe",
        r"C:\%TEMP%\spil-agent.exe",
        r"C:\con\spil-agent.exe",
        r"C:\Agent\other.exe",
        r"C:\a.\spil-agent.exe",
    ] {
        rejected(Shortcuts {
            agent: path.into(),
            ..example("windows")
        });
    }
}
