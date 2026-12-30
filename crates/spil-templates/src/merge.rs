//! Three-way updates of already namespaced template objects and their approval list.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use spil_model::button::{ActionStep, Button, Invoke, Variant};
use spil_model::config::{Config, ValidationError};
use spil_model::id::{ButtonId, PageId, ProfileId};
use spil_model::profile::{ProfileOverlay, flatten};
use spil_protocol::SideEffect;
use ts_rs::TS;

#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    #[error("template ID collision at {0}")]
    Collision(String),
    #[error("conflicting local and upstream changes at {0}")]
    Conflict(String),
    #[error("upstream deleted {0}, which has local edits")]
    UpstreamDeletion(String),
    #[error("locally deleted {0} changed upstream")]
    LocalDeletion(String),
    #[error("invalid merged configuration: {}", messages(.0))]
    Invalid(Vec<ValidationError>),
    #[error("profiles/{profile}/overrides/buttons/{button} navigates to missing page {page}")]
    MissingPage {
        profile: ProfileId,
        button: ButtonId,
        page: PageId,
    },
    #[error("invalid merged fields at {path}: {source}")]
    Fields {
        path: String,
        source: serde_json::Error,
    },
}

fn messages(errors: &[ValidationError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// `previous` is the installed upstream snapshot (empty for install), not the
/// last merged result. Only the four template collections participate.
pub(super) fn merge(
    current: &Config,
    previous: &Config,
    next: &Config,
) -> Result<Config, MergeError> {
    let mut merged = current.clone();
    merge_map(
        "buttons",
        &mut merged.buttons,
        &previous.buttons,
        &next.buttons,
    )?;
    merge_map("pages", &mut merged.pages, &previous.pages, &next.pages)?;
    merge_map(
        "profiles",
        &mut merged.profiles,
        &previous.profiles,
        &next.profiles,
    )?;
    merge_map(
        "contexts",
        &mut merged.contexts,
        &previous.contexts,
        &next.contexts,
    )?;
    merged.validate().map_err(MergeError::Invalid)?;
    // Profile validation intentionally prunes unplaced buttons before checking
    // navigation. Their authored overrides must not dangle after a page deletion.
    for (profile, layer) in &merged.profiles {
        let patches = patches(&layer.overrides).map_err(|source| MergeError::Fields {
            path: format!("profiles/{profile}/overrides"),
            source,
        })?;
        for (button, patch) in patches {
            let variants = patch.variants.iter().flatten().flat_map(|v| &v.actions);
            for step in patch.actions.iter().flatten().chain(variants) {
                if let ActionStep::Navigate { navigate } = step
                    && !merged.pages.contains_key(navigate)
                {
                    return Err(MergeError::MissingPage {
                        profile: profile.clone(),
                        button,
                        page: navigate.clone(),
                    });
                }
            }
        }
    }
    Ok(merged)
}

fn merge_map<K, T>(
    kind: &str,
    local: &mut BTreeMap<K, T>,
    previous: &BTreeMap<K, T>,
    next: &BTreeMap<K, T>,
) -> Result<(), MergeError>
where
    K: Ord + Clone + Display,
    T: Clone + PartialEq + Serialize + DeserializeOwned,
{
    for (id, new) in next {
        let path = format!("{kind}/{id}");
        match (previous.get(id), local.get_mut(id)) {
            (None, Some(_)) => return Err(MergeError::Collision(path)),
            (None, None) => {
                local.insert(id.clone(), new.clone());
            }
            (Some(old), _) if old == new => {}
            (Some(_), None) => return Err(MergeError::LocalDeletion(path)),
            (Some(old), Some(mine)) if mine == old => mine.clone_from(new),
            (Some(old), Some(mine)) => {
                let invalid = |source| MergeError::Fields {
                    path: path.clone(),
                    source,
                };
                let mut value = serde_json::to_value(&*mine).map_err(invalid)?;
                let before = serde_json::to_value(old).map_err(invalid)?;
                let after = serde_json::to_value(new).map_err(invalid)?;
                merge_fields(&path, &mut value, &before, &after)?;
                *mine = serde_json::from_value(value).map_err(invalid)?;
            }
        }
    }
    for (id, old) in previous {
        if !next.contains_key(id) && local.remove(id).is_some_and(|mine| mine != *old) {
            return Err(MergeError::UpstreamDeletion(format!("{kind}/{id}")));
        }
    }
    Ok(())
}

// Work on the canonical field representation: absence and an explicit null are
// distinct, and we never recurse into lists (particularly executable steps).
fn merge_fields(path: &str, local: &mut Value, old: &Value, new: &Value) -> Result<(), MergeError> {
    let (Some(local), Some(old), Some(new)) =
        (local.as_object_mut(), old.as_object(), new.as_object())
    else {
        return Err(MergeError::Conflict(path.into()));
    };
    for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let (before, after) = (old.get(key), new.get(key));
        if before == after || local.get(key) == after {
            continue;
        }
        if local.get(key) == before {
            if let Some(value) = after {
                local.insert(key.clone(), value.clone());
            } else {
                local.remove(key);
            }
            continue;
        }
        let field = format!("{path}/{key}");
        // Empty override maps are omitted by the model. A removal of their last
        // entry can coincide with an unrelated addition on the other side.
        let container = key == "overrides" || path.ends_with("/overrides");
        let empty = Value::Object(Default::default());
        if container {
            local.entry(key.clone()).or_insert_with(|| empty.clone());
        }
        let Some(mine) = local.get_mut(key) else {
            return Err(MergeError::Conflict(field));
        };
        let after = after
            .or_else(|| container.then_some(&empty))
            .ok_or_else(|| MergeError::Conflict(field.clone()))?;
        merge_fields(&field, mine, before.unwrap_or(&empty), after)?;
    }
    Ok(())
}

// ProfileOverlay's public iterator drops non-calls and variant boundaries.
// Read just the two list fields to retain exact positions and explicit clears.
#[derive(Deserialize)]
struct Patch {
    actions: Option<Vec<ActionStep>>,
    variants: Option<Vec<Variant>>,
}

fn patches(overlay: &ProfileOverlay) -> serde_json::Result<BTreeMap<ButtonId, Patch>> {
    #[derive(Deserialize)]
    struct Overrides {
        #[serde(default)]
        buttons: BTreeMap<ButtonId, Patch>,
    }
    Ok(serde_json::from_value::<Overrides>(serde_json::to_value(overlay)?)?.buttons)
}

#[derive(Serialize, Deserialize, TS, Debug, PartialEq, Clone)]
pub struct TemplateEffect {
    pub button: String,
    pub call: Invoke,
    pub side_effect: SideEffect,
    pub changed: bool,
}

impl TemplateEffect {
    fn new(button: &ButtonId, call: &Invoke, changed: bool) -> Self {
        // Only known built-ins get local classification. Unknown external calls
        // require network-level review regardless of claims in template data.
        let side_effect = match call.action.as_str() {
            "toggle" if call.connector.as_str() == "mock" => SideEffect::Local,
            id if id.starts_with("shell.") => SideEffect::Shell,
            id if id.starts_with("input.") => SideEffect::Input,
            "audio.play"
            | "media.play_pause"
            | "media.stop"
            | "media.next"
            | "media.previous"
            | "volume.set"
            | "volume.mute"
            | "volume.app_set"
            | "volume.app_mute"
            | "obs.scene.switch"
            | "obs.source.visibility"
            | "obs.mute.set"
            | "obs.mute.toggle"
            | "obs.record.start"
            | "obs.record.stop"
            | "obs.record.toggle"
            | "obs.replay.start"
            | "obs.replay.stop"
            | "obs.replay.toggle"
            | "obs.replay.save"
            | "obs.virtual_camera.start"
            | "obs.virtual_camera.stop"
            | "obs.virtual_camera.toggle" => SideEffect::Local,
            _ => SideEffect::Network,
        };
        Self {
            button: button.to_string(),
            call: call.clone(),
            side_effect,
            changed,
        }
    }
}

/// One row per authored invocation, including inactive variants and shadowed
/// bindings. An inherited change flags the source row rather than duplicating it
/// for every profile. Order: base, then profile ID; button ID, default, variants.
pub(super) fn effects(
    current: &Config,
    previous: &Config,
    next: &Config,
    merged: &Config,
) -> Vec<TemplateEffect> {
    // A profile may supply the invocation even when the button was already
    // present. Include its target on removal too, when a base step can reappear.
    let targets: BTreeSet<_> = [previous, next]
        .into_iter()
        .flat_map(|config| config.profiles.values())
        .flat_map(|profile| profile.overrides.invocations().map(|(id, _)| id))
        .collect();
    let belongs = |id: &ButtonId| {
        previous.buttons.contains_key(id) || next.buttons.contains_key(id) || targets.contains(id)
    };
    let Ok(rows) = review(current, merged, belongs) else {
        // Fail closed if the private overlay representation changes.
        return merged
            .invocations()
            .filter(|(id, _)| belongs(id))
            .map(|(id, call)| TemplateEffect::new(id, call, true))
            .collect();
    };
    rows.into_values().collect()
}

#[derive(Clone, Copy, Default)]
struct Lists<'a> {
    actions: &'a [ActionStep],
    variants: &'a [Variant],
}

impl<'a> From<&'a Button> for Lists<'a> {
    fn from(button: &'a Button) -> Self {
        Self {
            actions: &button.actions,
            variants: &button.variants,
        }
    }
}

impl<'a> From<&'a Patch> for Lists<'a> {
    fn from(patch: &'a Patch) -> Self {
        Self {
            actions: patch.actions.as_deref().unwrap_or_default(),
            variants: patch.variants.as_deref().unwrap_or_default(),
        }
    }
}

// Keep indices into the original lists, including delays and navigation.
fn visit(
    now: Lists<'_>,
    old: Lists<'_>,
    mut emit: impl FnMut(Option<usize>, usize, &Invoke, bool),
) {
    let mut list = |variant, steps: &[ActionStep], before: &[ActionStep]| {
        for (index, step) in steps.iter().enumerate() {
            if let ActionStep::Invoke(call) = step {
                emit(variant, index, call, before.get(index) != Some(step));
            }
        }
    };
    list(None, now.actions, old.actions);
    for (i, variant) in now.variants.iter().enumerate() {
        let before = old
            .variants
            .get(i)
            .filter(|v| v.when == variant.when)
            .map_or(&[][..], |v| v.actions.as_slice());
        list(Some(i), &variant.actions, before);
    }
}

type Slot = (Option<ProfileId>, ButtonId, Option<usize>, usize);

fn review(
    current: &Config,
    merged: &Config,
    belongs: impl Fn(&ButtonId) -> bool,
) -> serde_json::Result<BTreeMap<Slot, TemplateEffect>> {
    let mut rows = BTreeMap::new();
    let mut overlays = BTreeMap::new();
    let mut authored =
        |source: Option<&ProfileId>, id: &ButtonId, now: Lists<'_>, old: Lists<'_>| {
            visit(now, old, |variant, index, call, changed| {
                rows.insert(
                    (source.cloned(), id.clone(), variant, index),
                    TemplateEffect::new(id, call, changed),
                );
            });
        };
    for (id, button) in &merged.buttons {
        if belongs(id) {
            authored(
                None,
                id,
                button.into(),
                current.buttons.get(id).map(Lists::from).unwrap_or_default(),
            );
        }
    }
    for (profile, layer) in &merged.profiles {
        let now = patches(&layer.overrides)?;
        let old = current
            .profiles
            .get(profile)
            .map(|p| patches(&p.overrides))
            .transpose()?
            .unwrap_or_default();
        for (id, patch) in &now {
            if belongs(id) {
                authored(
                    Some(profile),
                    id,
                    patch.into(),
                    old.get(id).map(Lists::from).unwrap_or_default(),
                );
            }
        }
        overlays.insert(profile, now);
    }

    if rows.values().all(|effect| effect.changed) || current == merged {
        return Ok(rows);
    }

    // An override removal, extends change or new placement can expose an
    // unchanged declaration. Compare effective views, including local children.
    for profile in merged.profiles.keys() {
        let Ok(view) = flatten(merged, profile) else {
            continue;
        };
        let before = flatten(current, profile).ok();
        let layers = layer_order(merged, profile);
        for (id, button) in view.buttons.iter().filter(|(id, _)| belongs(id)) {
            let old = before
                .as_ref()
                .and_then(|v| v.buttons.get(id))
                .map(Lists::from)
                .unwrap_or_default();
            visit(button.into(), old, |variant, index, _, changed| {
                if !changed {
                    return;
                }
                let source = layers.iter().rev().copied().find(|p| {
                    overlays[p].get(id).is_some_and(|patch| {
                        if variant.is_some() {
                            patch.variants.is_some()
                        } else {
                            patch.actions.is_some()
                        }
                    })
                });
                if let Some(row) = rows.get_mut(&(source.cloned(), id.clone(), variant, index)) {
                    row.changed = true;
                }
            });
        }
    }
    Ok(rows)
}

// Flattened buttons do not retain provenance. Lists replace as units, so the
// last writer in the model's first-visit postorder owns every step in the list.
fn layer_order<'a>(config: &'a Config, profile: &'a ProfileId) -> Vec<&'a ProfileId> {
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![(profile, false)];
    while let Some((id, leaving)) = stack.pop() {
        if leaving {
            order.push(id);
        } else if seen.insert(id) {
            stack.push((id, true));
            stack.extend(config.profiles[id].extends.iter().rev().map(|p| (p, false)));
        }
    }
    order
}

#[cfg(test)]
mod tests;
