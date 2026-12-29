//! Per-device and per-kind layout preferences from `surfaces.yaml`.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::config::{Config, ValidationError};
use crate::id::{ButtonId, PageId, ProfileId};

/// Layouts keyed by `device:<id>` or `kind:<manifest.kind>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(transparent)]
#[schemars(extend("propertyNames" = serde_json::json!({
    "pattern": r"^(device|kind):\S(.{0,126}\S)?$"
})))]
pub struct SurfaceLayouts(pub BTreeMap<String, SurfaceLayout>);

/// One complete layout. A device entry does not inherit from a kind entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct SurfaceLayout {
    /// Preferred profile, subject to the device's permissions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub profile: Option<ProfileId>,
    /// For each page, map exact manifest control IDs to reusable button IDs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<PageId, BTreeMap<String, ButtonId>>>")]
    pub pages: BTreeMap<PageId, BTreeMap<String, ButtonId>>,
}

/// A problem within the selector named by [`ValidationError::location`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SurfaceLayoutError {
    #[error(
        "expected kind:<kind> or device:<id> with a nonblank ID of at most 128 bytes and no surrounding whitespace or control characters"
    )]
    InvalidSelector,
    #[error(
        "page \"{page}\" has invalid control ID {control:?}: expected 1–128 bytes without surrounding whitespace or control characters"
    )]
    InvalidControl { page: PageId, control: String },
    #[error("unknown preferred profile \"{0}\"")]
    UnknownProfile(ProfileId),
    #[error("unknown page \"{0}\"")]
    UnknownPage(PageId),
    #[error("page \"{page}\" control {control:?} references unknown button \"{button}\"")]
    UnknownButton {
        page: PageId,
        control: String,
        button: ButtonId,
    },
}

impl SurfaceLayouts {
    /// Prefer an exact device match, then an exact manifest kind match.
    pub fn select(&self, device: &str, kind: &str) -> Option<&SurfaceLayout> {
        self.0
            .get(&format!("device:{device}"))
            .or_else(|| self.0.get(&format!("kind:{kind}")))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Check all static references. Only the hub knows the connected device's
    /// manifest, permissions and effective profile.
    pub fn validate(&self, config: &Config) -> Result<(), Vec<ValidationError>> {
        let mut errors = Vec::new();
        for (selector, layout) in &self.0 {
            let mut report = |error: SurfaceLayoutError| {
                errors.push(ValidationError {
                    location: format!("surfaces/{selector}"),
                    kind: error.into(),
                });
            };
            if !matches!(selector.split_once(':'), Some(("kind" | "device", id)) if valid_id(id)) {
                report(SurfaceLayoutError::InvalidSelector);
                continue;
            }
            if let Some(profile) = &layout.profile
                && !config.profiles.contains_key(profile)
            {
                report(SurfaceLayoutError::UnknownProfile(profile.clone()));
            }
            for (page, bindings) in &layout.pages {
                if !config.pages.contains_key(page) {
                    report(SurfaceLayoutError::UnknownPage(page.clone()));
                }
                for (control, button) in bindings {
                    if !valid_id(control) {
                        report(SurfaceLayoutError::InvalidControl {
                            page: page.clone(),
                            control: control.clone(),
                        });
                    }
                    if !config.buttons.contains_key(button) {
                        report(SurfaceLayoutError::UnknownButton {
                            page: page.clone(),
                            control: control.clone(),
                            button: button.clone(),
                        });
                    }
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

// Manifest IDs are opaque and case-sensitive, unlike model IDs.
fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id == id.trim() && !id.contains(char::is_control)
}
