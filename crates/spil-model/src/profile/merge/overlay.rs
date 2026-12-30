use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::MergeError;
use crate::button::{ActionStep, Button, Icon, Invoke, Label, PressPolicy, Variant};
use crate::condition::Condition;
use crate::id::{ButtonId, PageId};
use crate::page::{GridSize, Page, Placement};

/// Per-ID edits. Omitted fields inherit, `null` clears an optional field,
/// and lists replace the entire inherited list (including when empty).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileOverlay {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<PageId, PageOverride>>")]
    pub(crate) pages: BTreeMap<PageId, PageOverride>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<ButtonId, ButtonOverride>>")]
    pub(crate) buttons: BTreeMap<ButtonId, ButtonOverride>,
}

// Only absence produces the outer None. A present null must deserialize
// against the actual field type, e.g. Option<Icon> or Vec<ActionStep>.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct PageOverride {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    remove: bool,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    notes: Option<Option<String>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    title: Option<Option<String>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    grid: Option<Option<GridSize>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<Placement>")]
    #[ts(optional)]
    pub(crate) placements: Option<Vec<Placement>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ButtonOverride {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    remove: bool,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    notes: Option<Option<String>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    label: Option<Option<Label>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    icon: Option<Option<Icon>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<ActionStep>")]
    #[ts(optional)]
    pub(crate) actions: Option<Vec<ActionStep>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "PressPolicy")]
    #[ts(optional)]
    press_policy: Option<PressPolicy>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    active_when: Option<Option<Condition>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    available_when: Option<Option<Condition>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<Variant>")]
    #[ts(optional)]
    pub(crate) variants: Option<Vec<Variant>>,
}

impl ProfileOverlay {
    pub(crate) fn state_paths(&self) -> impl Iterator<Item = &spil_protocol::StatePath> {
        self.buttons.values().flat_map(|button| {
            let conditions = button
                .active_when
                .iter()
                .flatten()
                .chain(button.available_when.iter().flatten())
                .chain(
                    button
                        .variants
                        .iter()
                        .flatten()
                        .map(|variant| &variant.when),
                );
            conditions
                .flat_map(Condition::state_paths)
                .chain(button.label.iter().flatten().flat_map(Label::state_paths))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty() && self.buttons.is_empty()
    }

    /// Authored calls by button ID, default steps before variant steps.
    pub fn invocations(&self) -> impl Iterator<Item = (&ButtonId, &Invoke)> {
        self.buttons.iter().flat_map(|(id, patch)| {
            let variants = patch.variants.iter().flatten().flat_map(|v| &v.actions);
            patch
                .actions
                .iter()
                .flatten()
                .chain(variants)
                .filter_map(move |step| match step {
                    ActionStep::Invoke(call) => Some((id, call)),
                    _ => None,
                })
        })
    }

    pub fn invocations_mut(&mut self) -> impl Iterator<Item = (&ButtonId, &mut Invoke)> {
        self.buttons.iter_mut().flat_map(|(id, patch)| {
            let variants = patch
                .variants
                .iter_mut()
                .flatten()
                .flat_map(|v| &mut v.actions);
            patch
                .actions
                .iter_mut()
                .flatten()
                .chain(variants)
                .filter_map(move |step| match step {
                    ActionStep::Invoke(call) => Some((id, call)),
                    _ => None,
                })
        })
    }

    /// Explicit icon values, skipping clears and inherited icons.
    pub fn icons(&self) -> impl Iterator<Item = (&ButtonId, &Icon)> {
        self.buttons
            .iter()
            .filter_map(|(id, patch)| Some((id, patch.icon.as_ref()?.as_ref()?)))
    }

    pub fn icons_mut(&mut self) -> impl Iterator<Item = (&ButtonId, &mut Icon)> {
        self.buttons
            .iter_mut()
            .filter_map(|(id, patch)| Some((id, patch.icon.as_mut()?.as_mut()?)))
    }

    pub(super) fn apply(
        &self,
        buttons: &mut BTreeMap<ButtonId, Button>,
        pages: &mut BTreeMap<PageId, Page>,
        members: &mut BTreeSet<PageId>,
        home: &PageId,
        dock: Option<&PageId>,
    ) -> Result<(), MergeError> {
        let mut removed = BTreeSet::new();
        for (id, patch) in &self.buttons {
            let button = buttons
                .get_mut(id)
                .ok_or_else(|| MergeError::UnknownButton(id.clone()))?;
            if patch.remove {
                if *patch
                    != (ButtonOverride {
                        remove: true,
                        ..Default::default()
                    })
                {
                    return Err(MergeError::MixedButtonRemoval(id.clone()));
                }
                buttons.remove(id);
                removed.insert(id);
            } else {
                replace(&mut button.notes, &patch.notes);
                replace(&mut button.label, &patch.label);
                replace(&mut button.icon, &patch.icon);
                replace(&mut button.actions, &patch.actions);
                replace(&mut button.press_policy, &patch.press_policy);
                replace(&mut button.active_when, &patch.active_when);
                replace(&mut button.available_when, &patch.available_when);
                replace(&mut button.variants, &patch.variants);
            }
        }
        // Prune inherited placements before applying explicit replacements:
        // a new placement naming a removed button must still fail validation.
        if !removed.is_empty() {
            for page in pages.values_mut() {
                page.placements.retain(|p| !removed.contains(&p.button));
            }
        }
        for (id, patch) in &self.pages {
            let page = pages
                .get_mut(id)
                .ok_or_else(|| MergeError::UnknownPage(id.clone()))?;
            if !members.contains(id) && dock != Some(id) {
                return Err(MergeError::NonMember(id.clone()));
            }
            if patch.remove {
                if *patch
                    != (PageOverride {
                        remove: true,
                        ..Default::default()
                    })
                {
                    return Err(MergeError::MixedPageRemoval(id.clone()));
                }
                if id == home {
                    return Err(MergeError::RemoveHome(id.clone()));
                }
                if dock == Some(id) {
                    return Err(MergeError::RemoveDock(id.clone()));
                }
                pages.remove(id);
                members.remove(id);
            } else {
                replace(&mut page.notes, &patch.notes);
                replace(&mut page.title, &patch.title);
                replace(&mut page.grid, &patch.grid);
                replace(&mut page.placements, &patch.placements);
            }
        }
        Ok(())
    }
}

fn replace<T: Clone>(field: &mut T, patch: &Option<T>) {
    if let Some(value) = patch {
        field.clone_from(value);
    }
}
