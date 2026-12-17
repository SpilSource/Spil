use spil_platform::{Input, KeyChord, Media, Modifier, NamedKey, PlatformError};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::keys::{self, Stroke};

#[derive(Debug)]
pub(crate) struct Keyboard;

impl Input for Keyboard {
    fn press_chord(&self, chord: &KeyChord) -> Result<(), PlatformError> {
        let held = keys::chord(chord, scan)?;
        send(&keys::transitions(&held))
    }

    fn type_text(&self, mut text: &str) -> Result<(), PlatformError> {
        // Bound each SendInput buffer without splitting a surrogate pair.
        while !text.is_empty() {
            let (batch, rest) = text.split_at(text.floor_char_boundary(2048));
            send(&keys::text(batch).collect::<Vec<_>>())?;
            text = rest;
        }
        Ok(())
    }
}

impl Media for Keyboard {
    fn play_pause(&self) -> Result<(), PlatformError> {
        tap(VK_MEDIA_PLAY_PAUSE)
    }

    fn next(&self) -> Result<(), PlatformError> {
        tap(VK_MEDIA_NEXT_TRACK)
    }

    fn previous(&self) -> Result<(), PlatformError> {
        tap(VK_MEDIA_PREV_TRACK)
    }

    fn stop(&self) -> Result<(), PlatformError> {
        tap(VK_MEDIA_STOP)
    }
}

fn tap(vk: VIRTUAL_KEY) -> Result<(), PlatformError> {
    send(&keys::transitions(&[Stroke::Virtual(vk.0 as u8)]))
}

#[allow(unsafe_code)]
fn scan(unit: u16) -> i16 {
    // SAFETY: All handles are borrowed, the process ID output is optional, and
    // thread ID zero selects the caller's layout if there is no foreground window.
    unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        VkKeyScanExW(unit, GetKeyboardLayout(thread))
    }
}

fn send(events: &[(Stroke, bool)]) -> Result<(), PlatformError> {
    let sent = inject(events);
    if sent == events.len() {
        return Ok(());
    }
    let releases = keys::releases(&events[..sent]);
    if !releases.is_empty() {
        inject(&releases);
    }
    Err(PlatformError::Unavailable(format!(
        "SendInput inserted {sent} of {} events",
        events.len()
    )))
}

#[allow(unsafe_code)]
fn inject(events: &[(Stroke, bool)]) -> usize {
    let inputs: Vec<_> = events
        .iter()
        .map(|&(stroke, up)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: keyboard_input(stroke, up),
            },
        })
        .collect();
    // SAFETY: The live slice contains only INPUT_KEYBOARD unions initialized
    // through `ki`. The ABI size includes the largest union member.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) as usize }
}

fn keyboard_input(stroke: Stroke, up: bool) -> KEYBDINPUT {
    let mut input = KEYBDINPUT::default();
    match stroke {
        Stroke::Unicode(unit) => {
            input.wScan = unit;
            input.dwFlags = KEYEVENTF_UNICODE;
        }
        Stroke::Modifier(modifier) => {
            input.wVk = match modifier {
                Modifier::Ctrl => VK_CONTROL,
                Modifier::Alt => VK_MENU,
                Modifier::Shift => VK_SHIFT,
                Modifier::Meta => VK_LWIN,
            }
        }
        Stroke::Virtual(vk) => input.wVk = VIRTUAL_KEY(vk.into()),
        Stroke::Named(key) => {
            input.wVk = match key {
                NamedKey::Enter => VK_RETURN,
                NamedKey::Escape => VK_ESCAPE,
                NamedKey::Tab => VK_TAB,
                NamedKey::Space => VK_SPACE,
                NamedKey::Backspace => VK_BACK,
                NamedKey::Delete => VK_DELETE,
                NamedKey::Insert => VK_INSERT,
                NamedKey::Home => VK_HOME,
                NamedKey::End => VK_END,
                NamedKey::PageUp => VK_PRIOR,
                NamedKey::PageDown => VK_NEXT,
                NamedKey::Up => VK_UP,
                NamedKey::Down => VK_DOWN,
                NamedKey::Left => VK_LEFT,
                NamedKey::Right => VK_RIGHT,
                NamedKey::Function(n) => VIRTUAL_KEY(VK_F1.0 + u16::from(n) - 1),
            }
        }
    }
    if matches!(
        input.wVk,
        VK_LWIN
            | VK_DELETE
            | VK_INSERT
            | VK_HOME
            | VK_END
            | VK_PRIOR
            | VK_NEXT
            | VK_UP
            | VK_DOWN
            | VK_LEFT
            | VK_RIGHT
            | VK_MEDIA_NEXT_TRACK
            | VK_MEDIA_PREV_TRACK
            | VK_MEDIA_PLAY_PAUSE
            | VK_MEDIA_STOP
    ) {
        input.dwFlags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        input.dwFlags |= KEYEVENTF_KEYUP;
    }
    input
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_navigation_and_media_extended_flags_on_release() {
        for stroke in [
            Stroke::Named(NamedKey::Delete),
            Stroke::Virtual(VK_MEDIA_STOP.0 as u8),
        ] {
            assert_eq!(keyboard_input(stroke, false).dwFlags, KEYEVENTF_EXTENDEDKEY);
            assert_eq!(
                keyboard_input(stroke, true).dwFlags,
                KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP
            );
        }
        assert_eq!(
            keyboard_input(Stroke::Named(NamedKey::Function(24)), false).wVk,
            VK_F24
        );
    }

    #[test]
    fn unicode_events_leave_the_virtual_key_zero() {
        let key = keyboard_input(Stroke::Unicode(0xd83d), true);
        assert_eq!(key.wVk, VIRTUAL_KEY(0));
        assert_eq!(key.wScan, 0xd83d);
        assert_eq!(key.dwFlags, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
    }
}
