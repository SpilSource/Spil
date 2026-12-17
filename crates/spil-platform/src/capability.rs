use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

/// A feature the agent can use on the current OS, one per platform trait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Shell,
    Input,
    Media,
    Volume,
    AudioOut,
    FocusedWindow,
    Tray,
    Notify,
    Autostart,
    UpdateInstall,
    Paths,
}

impl Capability {
    pub const ALL: [Capability; 11] = [
        Capability::Shell,
        Capability::Input,
        Capability::Media,
        Capability::Volume,
        Capability::AudioOut,
        Capability::FocusedWindow,
        Capability::Tray,
        Capability::Notify,
        Capability::Autostart,
        Capability::UpdateInstall,
        Capability::Paths,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Capability::Shell => "shell",
            Capability::Input => "input",
            Capability::Media => "media",
            Capability::Volume => "volume",
            Capability::AudioOut => "audio_out",
            Capability::FocusedWindow => "focused_window",
            Capability::Tray => "tray",
            Capability::Notify => "notify",
            Capability::Autostart => "autostart",
            Capability::UpdateInstall => "update_install",
            Capability::Paths => "paths",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The capabilities a platform implements for real, in declaration order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilitySet(BTreeSet<Capability>);

impl CapabilitySet {
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, capability: Capability) -> bool {
        self.0.insert(capability)
    }

    #[must_use]
    pub fn contains(&self, capability: Capability) -> bool {
        self.0.contains(&capability)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = Capability> + '_ {
        self.0.iter().copied()
    }
}

impl FromIterator<Capability> for CapabilitySet {
    fn from_iter<I: IntoIterator<Item = Capability>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_tracks_membership_and_order() {
        let mut set = CapabilitySet::empty();
        assert!(set.is_empty());
        set.insert(Capability::Shell);
        set.insert(Capability::Paths);
        set.insert(Capability::Shell);
        assert!(set.contains(Capability::Shell));
        assert!(!set.contains(Capability::Tray));
        assert_eq!(set.len(), 2);
        let order: Vec<_> = set.iter().collect();
        assert_eq!(order, vec![Capability::Shell, Capability::Paths]);
    }

    #[test]
    fn all_lists_every_capability_once() {
        let set: CapabilitySet = Capability::ALL.into_iter().collect();
        assert_eq!(set.len(), Capability::ALL.len());
        assert_eq!(Capability::ALL.len(), 11);
    }

    #[test]
    fn names_are_snake_case_and_match_serde() {
        assert_eq!(Capability::AudioOut.to_string(), "audio_out");
        assert_eq!(Capability::FocusedWindow.name(), "focused_window");
        for capability in Capability::ALL {
            let json = serde_json::to_string(&capability).unwrap();
            assert_eq!(json, format!("\"{}\"", capability.name()));
        }
    }
}
