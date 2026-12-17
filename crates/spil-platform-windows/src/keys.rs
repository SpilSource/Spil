use spil_platform::{Key, KeyChord, Modifier, NamedKey, PlatformError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stroke {
    Modifier(Modifier),
    Named(NamedKey),
    Virtual(u8),
    Unicode(u16),
}

pub(crate) fn chord(
    chord: &KeyChord,
    scan: impl FnOnce(u16) -> i16,
) -> Result<Vec<Stroke>, PlatformError> {
    let mut held = chord.clone();
    let key = match chord.key() {
        Key::Named(NamedKey::Function(n)) if !(1..=24).contains(&n) => {
            return Err(PlatformError::InvalidArgument("expected F1–F24".into()));
        }
        Key::Named(key) => Stroke::Named(key),
        Key::Char(c) => {
            let invalid = || {
                PlatformError::InvalidArgument(
                    "character cannot be entered as a chord on this keyboard layout".into(),
                )
            };
            if c.is_control() || c.len_utf16() != 1 {
                return Err(invalid());
            }
            // VkKeyScanExW packs the virtual key and required shift state into a SHORT.
            let [vk, state] = scan(c as u16).to_le_bytes();
            if vk == 0 || state & !7 != 0 {
                return Err(invalid());
            }
            for (bit, modifier) in [
                (1, Modifier::Shift),
                (2, Modifier::Ctrl),
                (4, Modifier::Alt),
            ] {
                if state & bit != 0 {
                    held = held.with_modifier(modifier);
                }
            }
            Stroke::Virtual(vk)
        }
    };
    Ok(held
        .modifiers()
        .map(Stroke::Modifier)
        .chain([key])
        .collect())
}

pub(crate) fn transitions(keys: &[Stroke]) -> Vec<(Stroke, bool)> {
    keys.iter()
        .map(|&key| (key, false))
        .chain(keys.iter().rev().map(|&key| (key, true)))
        .collect()
}

pub(crate) fn text(text: &str) -> impl Iterator<Item = (Stroke, bool)> {
    text.encode_utf16().flat_map(|unit| {
        let key = Stroke::Unicode(unit);
        [(key, false), (key, true)]
    })
}

pub(crate) fn releases(sent: &[(Stroke, bool)]) -> Vec<(Stroke, bool)> {
    // Both chords and UTF-16 pairs release in last-in, first-out order.
    let mut held = Vec::new();
    for &(key, up) in sent {
        if up {
            held.pop();
        } else {
            held.push((key, true));
        }
    }
    held.reverse();
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_layout_modifiers_and_releases_in_reverse() {
        let chord = chord(
            &KeyChord::new(Key::Char('@')).with_modifier(Modifier::Ctrl),
            |unit| {
                assert_eq!(unit, b'@' as u16);
                0x0651 // AltGr+Q
            },
        )
        .unwrap();
        let ctrl = Stroke::Modifier(Modifier::Ctrl);
        let alt = Stroke::Modifier(Modifier::Alt);
        let q = Stroke::Virtual(b'Q');
        assert_eq!(
            transitions(&chord),
            [
                (ctrl, false),
                (alt, false),
                (q, false),
                (q, true),
                (alt, true),
                (ctrl, true),
            ]
        );
    }

    #[test]
    fn rejects_unmappable_chords_without_truncating_characters() {
        for (c, mapping) in [('é', -1), ('😀', 0x41), ('\n', 0x0a), ('x', 0x0858)] {
            assert!(matches!(
                chord(&KeyChord::new(Key::Char(c)), |_| mapping),
                Err(PlatformError::InvalidArgument(_))
            ));
        }
    }

    #[test]
    fn function_keys_are_limited_to_f1_through_f24() {
        for n in [0, 1, 24, 25, 255] {
            let key = NamedKey::Function(n);
            let result = chord(&KeyChord::new(Key::Named(key)), |_| -1);
            if (1..=24).contains(&n) {
                assert_eq!(result.unwrap(), [Stroke::Named(key)]);
            } else {
                assert!(matches!(result, Err(PlatformError::InvalidArgument(_))));
            }
        }
    }

    #[test]
    fn unicode_text_pairs_each_utf16_unit() {
        assert_eq!(
            text("a😀").collect::<Vec<_>>(),
            [
                (Stroke::Unicode(97), false),
                (Stroke::Unicode(97), true),
                (Stroke::Unicode(0xd83d), false),
                (Stroke::Unicode(0xd83d), true),
                (Stroke::Unicode(0xde00), false),
                (Stroke::Unicode(0xde00), true),
            ]
        );
    }

    #[test]
    fn short_send_only_releases_still_held_keys() {
        let ctrl = Stroke::Modifier(Modifier::Ctrl);
        let x = Stroke::Virtual(b'X');
        let events = transitions(&[ctrl, x]);
        assert_eq!(releases(&events[..2]), [(x, true), (ctrl, true)]);
        assert_eq!(releases(&events[..3]), [(ctrl, true)]);
        let events: Vec<_> = text("hi").collect();
        assert_eq!(releases(&events[..3]), [(Stroke::Unicode(105), true)]);
        assert!(releases(&events).is_empty());
    }
}
