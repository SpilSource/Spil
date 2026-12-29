use anyhow::{Context, Result, ensure};

use super::Platform;

// Match spil-model's ID grammar without adding a model dependency to the agent.
pub(super) fn id(value: &str) -> bool {
    value.len() <= 128
        && value.split('.').all(|segment| {
            let mut bytes = segment.bytes();
            let alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
            bytes.next().is_some_and(alnum) && bytes.all(|b| alnum(b) || matches!(b, b'_' | b'-'))
        })
}

pub(super) fn title(value: &str) -> bool {
    value.len() <= 64
        && value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !value.ends_with(' ')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'-'))
}

pub(super) fn hotkey(platform: Platform, value: &str) -> Result<(&str, &str)> {
    let (mods, key) = value
        .rsplit_once('+')
        .context("expected a chord such as Ctrl+Alt+L")?;
    ensure!(
        mods == "CTRL+ALT"
            || (matches!(platform, Platform::Hyprland) && matches!(mods, "SUPER" | "SUPER+SHIFT")),
        "expected Ctrl+Alt (Hyprland also supports Super or Super+Shift)"
    );
    ensure!(
        key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric(),
        "expected one letter or digit"
    );
    Ok((mods, key))
}

// The target need not be the host. Check the original spelling, including
// components that a host Path parser might silently normalize away.
pub(super) fn agent(platform: Platform, value: &str) -> bool {
    let (relative, separator, name) = match platform {
        Platform::Hyprland => (value.strip_prefix('/'), '/', "spil-agent"),
        Platform::Windows => {
            if !value.starts_with(|c: char| c.is_ascii_alphabetic()) {
                return false;
            }
            (value[1..].strip_prefix(":\\"), '\\', "spil-agent.exe")
        }
    };
    let Some(relative) = relative else {
        return false;
    };
    let mut parts = relative.split(separator);
    value.len() < 260
        && parts.next_back() == Some(name)
        && parts.all(|part| {
            !part.is_empty()
                && !part.starts_with(' ')
                && !part.ends_with(['.', ' '])
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'.' | b'-' | b'_'))
                && !(matches!(platform, Platform::Windows) && device_name(part))
        })
}

fn device_name(part: &str) -> bool {
    let stem = part.split_once('.').map_or(part, |(stem, _)| stem);
    matches!(
        stem.trim_end().to_ascii_uppercase().as_bytes(),
        b"CON"
            | b"PRN"
            | b"AUX"
            | b"NUL"
            | [b'C', b'O', b'M', b'0'..=b'9']
            | [b'L', b'P', b'T', b'0'..=b'9']
    )
}
