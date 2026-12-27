use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::id::{PageId, ProfileId};

mod merge;
pub use merge::{MergeError, ProfileOverlay, flatten};

/// How a button whose `available_when` fails is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableStyle {
    #[default]
    Grey,
    Hide,
}

impl UnavailableStyle {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: ProfileId,
    /// Free-form note; takes the place of YAML comments, which the UI does not preserve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<ProfileId>>")]
    pub extends: Vec<ProfileId>,
    pub home: PageId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<PageId>>")]
    pub pages: Vec<PageId>,
    /// A page whose placements are shown on every page of the profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub dock: Option<PageId>,
    #[serde(default, skip_serializing_if = "UnavailableStyle::is_default")]
    #[ts(optional, as = "Option<UnavailableStyle>")]
    pub unavailable: UnavailableStyle,
    #[serde(default, skip_serializing_if = "ProfileOverlay::is_empty")]
    #[ts(optional, as = "Option<ProfileOverlay>")]
    pub overrides: ProfileOverlay,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_with_defaults() {
        let p: Profile =
            serde_json::from_value(json!({"id": "desk", "home": "main", "pages": ["main"]}))
                .unwrap();
        assert_eq!(p.unavailable, UnavailableStyle::Grey);
        assert!(p.extends.is_empty());
        assert_eq!(p.dock, None);
        assert_eq!(
            serde_json::to_value(&p).unwrap(),
            json!({"id": "desk", "home": "main", "pages": ["main"]})
        );
    }

    #[test]
    fn parses_everything() {
        let p: Profile = serde_json::from_value(json!({
            "id": "gaming", "notes": "n", "title": "T", "extends": ["desk"], "home": "g",
            "pages": ["g", "h"], "dock": "dock", "unavailable": "hide"
        }))
        .unwrap();
        assert_eq!(p.unavailable, UnavailableStyle::Hide);
        assert_eq!(p.extends[0].as_str(), "desk");
        assert_eq!(p.dock.as_ref().map(|d| d.as_str()), Some("dock"));
        assert_eq!(
            serde_json::to_value(&p).unwrap()["unavailable"],
            json!("hide")
        );
    }

    #[test]
    fn requires_home_and_rejects_unknown() {
        assert!(serde_json::from_value::<Profile>(json!({"id": "a", "pages": []})).is_err());
        assert!(
            serde_json::from_value::<Profile>(json!({"id": "a", "home": "m", "x": 1})).is_err()
        );
        assert!(
            serde_json::from_value::<Profile>(
                json!({"id": "a", "home": "m", "unavailable": "blink"})
            )
            .is_err()
        );
    }
}
