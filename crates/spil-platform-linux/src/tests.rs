use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use spil_platform::{
    Capability, Key, KeyChord, Modifier, NamedKey, Platform, PlatformError, WindowInfo,
};
use tempfile::TempDir;

struct Bin(TempDir);

impl Bin {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn tool(&self, name: &str, script: &str) {
        let file = self.0.path().join(name);
        fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn calls(&self, name: &str) -> String {
        fs::read_to_string(self.0.path().join(format!("{name}.log"))).unwrap()
    }

    fn platform(&self, keyboard: bool) -> Platform {
        super::probe(
            self.0.path().as_os_str(),
            || keyboard,
            Some(self.0.path().join("events")),
            Some(self.0.path().join("pulse/native").into_os_string()),
        )
    }
}

#[test]
fn failed_or_missing_session_probes_do_not_advertise_capabilities() {
    let bin = Bin::new();
    bin.tool("playerctl", "exit 1");
    bin.tool("hyprctl", "echo 'not running'");
    bin.tool("wpctl", "echo 'Volume: NaN'");
    bin.tool("pactl", "echo '[]'");
    bin.tool("wtype", "exit 0");
    bin.tool("notify-send", "exit 0");
    bin.tool("busctl", "exit 1");
    let p = bin.platform(false);
    assert_eq!(
        p.capabilities(),
        [Capability::Shell, Capability::Paths].into_iter().collect()
    );
    assert!(!p.volume().supports_app_volume());
    assert!(p.media().play_pause().unwrap_err().is_unsupported());
}

#[test]
fn read_only_probes_and_literal_notification_arguments() {
    let bin = Bin::new();
    bin.tool(
        "busctl",
        r#"
        case "$*" in
            *--auto-start=no*IsStatusNotifierHostRegistered*) echo 'v b true';;
            *--auto-start=no*GetCapabilities*) echo 'as 0';;
            *) exit 1;;
        esac"#,
    );
    bin.tool("notify-send", r#"printf '%s\n' "$@" >> "$0.log""#);
    bin.tool(
        "playerctl",
        r#"
        case "$*" in
            --list-all) exit 0;;
            stop) exit 1;;
            *) echo "$*" >> "$0.log";;
        esac"#,
    );
    let p = bin.platform(false);
    assert!(p.capabilities().contains(Capability::Tray));
    assert!(p.capabilities().contains(Capability::Notify));
    assert!(p.capabilities().contains(Capability::Media));
    p.notify().notify("--action=bad", "-a $(bad) <b>&").unwrap();
    assert_eq!(
        bin.calls("notify-send"),
        "--\n--action=bad\n-a $(bad) &lt;b&gt;&amp;\n"
    );
    p.media().play_pause().unwrap();
    p.media().next().unwrap();
    p.media().previous().unwrap();
    assert!(matches!(
        p.media().stop(),
        Err(PlatformError::Unavailable(_))
    ));
    assert_eq!(bin.calls("playerctl"), "play-pause\nnext\nprevious\n");
}

#[test]
fn wtype_never_parses_text_as_flags_and_releases_modifiers() {
    let bin = Bin::new();
    bin.tool("wtype", r#"printf '[%s]' "$@" >> "$0.log""#);
    let p = bin.platform(true);
    assert!(p.capabilities().contains(Capability::Input));
    p.input().type_text("-M ctrl $(bad)").unwrap();
    p.input()
        .press_chord(
            &KeyChord::new(Key::Named(NamedKey::Enter))
                .with_modifier(Modifier::Ctrl)
                .with_modifier(Modifier::Meta),
        )
        .unwrap();
    p.input()
        .press_chord(&KeyChord::new(Key::Char('-')))
        .unwrap();
    assert!(
        p.input()
            .press_chord(&KeyChord::new(Key::Named(NamedKey::Function(25))))
            .is_err()
    );
    assert!(p.input().type_text("a\0b").is_err());
    assert_eq!(
        bin.calls("wtype"),
        "[--][-M ctrl $(bad)][-M][ctrl][-M][logo][-k][Return][-m][logo][-m][ctrl][-k][U002D]"
    );
}

#[test]
fn master_volume_is_normalized_and_app_support_requires_pactl_json() {
    let bin = Bin::new();
    bin.tool(
        "wpctl",
        r#"
        if [ "$*" = "get-volume @DEFAULT_AUDIO_SINK@" ]; then
            echo 'Volume: 1.20 [MUTED]'
        else
            echo "$*" >> "$0.log"
        fi"#,
    );
    bin.tool("pactl", "echo 'Sink Input #3'");
    let p = bin.platform(false);
    let v = p.volume();
    assert!(p.capabilities().contains(Capability::Volume));
    assert_eq!(v.volume().unwrap(), 1.0);
    assert!(v.is_muted().unwrap());
    assert!(!v.supports_app_volume());
    assert!(
        v.set_app_muted("player", true)
            .unwrap_err()
            .is_unsupported()
    );
    for level in [f32::NAN, f32::INFINITY, -0.5, 1.1] {
        assert!(matches!(
            v.set_volume(level),
            Err(PlatformError::InvalidArgument(_))
        ));
    }
    v.set_volume(0.25).unwrap();
    v.set_muted(false).unwrap();
    assert_eq!(
        bin.calls("wpctl"),
        "set-volume @DEFAULT_AUDIO_SINK@ 0.25\nset-mute @DEFAULT_AUDIO_SINK@ 0\n"
    );
}

#[test]
fn probing_without_a_session_socket_does_not_autospawn_pulse() {
    let bin = Bin::new();
    bin.tool("wpctl", "echo 'Volume: 0.50'");
    bin.tool("pactl", r#"echo "$PULSE_SERVER" > "$0.log"; echo '[]'"#);
    let p = super::probe(bin.0.path().as_os_str(), || false, None, None);
    assert!(!p.volume().supports_app_volume());
    assert!(!bin.0.path().join("pactl.log").exists());
    let p = bin.platform(false);
    assert!(p.volume().supports_app_volume());
    assert_eq!(
        bin.calls("pactl").trim(),
        bin.0.path().join("pulse/native").to_string_lossy()
    );
}

#[test]
fn app_volume_targets_all_exact_matches_and_passes_only_numeric_stream_ids() {
    let bin = Bin::new();
    bin.tool("wpctl", "echo 'Volume: 0.40'");
    bin.tool(
        "pactl",
        r#"
        if [ "$*" = "--format=json list sink-inputs" ]; then
            echo '[
                {"index":1,"properties":{"application.process.binary":"firefox"}},
                {"index":2,"properties":{"application.name":"Firefox"}},
                {"index":3,"properties":{"application.name":"Firefox Beta"}},
                {"index":4,"properties":{"application.name":"--help"}}]'
        else
            echo "$*" >> "$0.log"
        fi"#,
    );
    let p = bin.platform(false);
    let v = p.volume();
    assert!(v.supports_app_volume());
    assert!(!v.is_muted().unwrap());
    assert_eq!(v.volume().unwrap(), 0.4);
    v.set_app_volume("firefox", 0.5).unwrap();
    v.set_app_muted("--help", true).unwrap();
    assert!(matches!(
        v.set_app_muted("fox", true),
        Err(PlatformError::Unavailable(_))
    ));
    assert!(matches!(
        v.set_app_volume("firefox", f32::NAN),
        Err(PlatformError::InvalidArgument(_))
    ));
    assert_eq!(
        bin.calls("pactl"),
        "set-sink-input-volume 1 50%\nset-sink-input-volume 2 50%\nset-sink-input-mute 4 1\n"
    );
}

#[test]
fn hyprland_current_and_focus_subscription_preserve_titles_and_cancel() {
    let bin = Bin::new();
    let listener = UnixListener::bind(bin.0.path().join("events")).unwrap();
    bin.tool(
        "hyprctl",
        r#"
        [ "$*" = "-j activewindow" ] || exit 1
        echo '{"class":"code","title":"Hello, World","pid":14}'"#,
    );
    let p = bin.platform(false);
    assert!(p.capabilities().contains(Capability::FocusedWindow));
    let focus = p.focused_window();
    assert_eq!(
        focus.current().unwrap(),
        Some(WindowInfo {
            process_name: "code".into(),
            title: "Hello, World".into(),
        })
    );
    bin.tool("hyprctl", "echo '{}'");
    assert_eq!(focus.current().unwrap(), None);
    bin.tool("hyprctl", "echo '{\"error\":\"boom\"}'");
    assert!(focus.current().is_err());

    let (tx, rx) = mpsc::channel();
    let sub = focus.watch(Arc::new(move |w| tx.send(w).unwrap())).unwrap();
    let (mut socket, _) = listener.accept().unwrap();
    writeln!(
        socket,
        "workspace>>1\nactivewindow>>foot,a,b\nactivewindow>>,"
    )
    .unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        Some(WindowInfo {
            process_name: "foot".into(),
            title: "a,b".into(),
        })
    );
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), None);
    drop(sub);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}
