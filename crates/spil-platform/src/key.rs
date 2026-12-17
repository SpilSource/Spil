use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Meta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NamedKey {
    Enter,
    Escape,
    Tab,
    Space,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    /// F1 to F24.
    Function(#[serde(deserialize_with = "function_key")] u8),
}

fn function_key<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    match u8::deserialize(deserializer)? {
        key @ 1..=24 => Ok(key),
        _ => Err(serde::de::Error::custom(
            "expected a function key from F1 to F24",
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Named(NamedKey),
    Char(char),
}

/// A key pressed together with a set of held modifiers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyChord {
    modifiers: BTreeSet<Modifier>,
    key: Key,
}

impl KeyChord {
    #[must_use]
    pub fn new(key: Key) -> Self {
        Self {
            modifiers: BTreeSet::new(),
            key,
        }
    }

    #[must_use]
    pub fn with_modifier(mut self, modifier: Modifier) -> Self {
        self.modifiers.insert(modifier);
        self
    }

    #[must_use]
    pub fn key(&self) -> Key {
        self.key
    }

    pub fn modifiers(&self) -> impl Iterator<Item = Modifier> + '_ {
        self.modifiers.iter().copied()
    }

    #[must_use]
    pub fn has_modifier(&self, modifier: Modifier) -> bool {
        self.modifiers.contains(&modifier)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_physical_function_keys_are_accepted() {
        for n in [0, 1, 24, 25, 255] {
            let key = serde_json::from_value::<NamedKey>(serde_json::json!({"function":n}));
            assert_eq!(key.is_ok(), (1..=24).contains(&n), "F{n}");
        }
    }

    #[test]
    fn chord_collects_unique_modifiers() {
        let chord = KeyChord::new(Key::Char('c'))
            .with_modifier(Modifier::Ctrl)
            .with_modifier(Modifier::Shift)
            .with_modifier(Modifier::Ctrl);
        assert_eq!(chord.key(), Key::Char('c'));
        assert_eq!(
            chord.modifiers().collect::<Vec<_>>(),
            vec![Modifier::Ctrl, Modifier::Shift]
        );
    }

    #[test]
    fn modifiers_report_membership() {
        let chord = KeyChord::new(Key::Named(NamedKey::Enter)).with_modifier(Modifier::Alt);
        assert!(chord.has_modifier(Modifier::Alt));
        assert!(!chord.has_modifier(Modifier::Meta));
    }

    #[test]
    fn chord_round_trips_through_json() {
        let chord = KeyChord::new(Key::Named(NamedKey::Function(5))).with_modifier(Modifier::Meta);
        let json = serde_json::to_string(&chord).unwrap();
        assert_eq!(serde_json::from_str::<KeyChord>(&json).unwrap(), chord);
    }
}
