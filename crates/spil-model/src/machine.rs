use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::id::MachineGroupId;

/// Named set of machines that a connector or button can target together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct MachineGroup {
    pub id: MachineGroupId,
    /// Free-form note; takes the place of YAML comments, which the UI does not preserve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes: Option<String>,
    pub members: Vec<String>,
}

/// Canonical application name mapped to the spellings different machines report for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(transparent)]
pub struct AppAliases(pub BTreeMap<String, Vec<String>>);

impl AppAliases {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the canonical name for a reported name, ignoring case.
    pub fn normalize(&self, raw: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(canonical, aliases)| {
                canonical.eq_ignore_ascii_case(raw)
                    || aliases.iter().any(|alias| alias.eq_ignore_ascii_case(raw))
            })
            .map(|(canonical, _)| canonical.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn machine_group_round_trips() {
        let g: MachineGroup =
            serde_json::from_value(json!({"id": "desks", "members": ["desk-pc", "laptop"]}))
                .unwrap();
        assert_eq!(g.members, ["desk-pc", "laptop"]);
        assert_eq!(
            serde_json::to_value(&g).unwrap(),
            json!({"id": "desks", "members": ["desk-pc", "laptop"]})
        );
        assert!(
            serde_json::from_value::<MachineGroup>(json!({"id": "a", "members": [], "x": 1}))
                .is_err()
        );
    }

    fn aliases() -> AppAliases {
        serde_json::from_value(
            json!({"cs2": ["Counter-Strike 2", "cs2.exe"], "obs": ["OBS Studio"]}),
        )
        .unwrap()
    }

    #[test]
    fn normalizes_aliases_case_insensitively() {
        let a = aliases();
        assert_eq!(a.normalize("counter-strike 2"), Some("cs2"));
        assert_eq!(a.normalize("CS2.EXE"), Some("cs2"));
        assert_eq!(a.normalize("OBS Studio"), Some("obs"));
    }

    #[test]
    fn canonical_name_matches_itself_and_unknowns_do_not() {
        let a = aliases();
        assert_eq!(a.normalize("CS2"), Some("cs2"));
        assert_eq!(a.normalize("firefox"), None);
        assert_eq!(a.normalize(""), None);
    }

    #[test]
    fn serializes_transparently() {
        assert_eq!(
            serde_json::to_value(aliases()).unwrap(),
            json!({"cs2": ["Counter-Strike 2", "cs2.exe"], "obs": ["OBS Studio"]})
        );
    }
}
