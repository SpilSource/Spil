//! Qualify a template's local definitions and references before merging with hub data.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::asset::AssetRef;
use crate::button::{ActionStep, Icon, Variant};
use crate::config::Config;
use crate::id::{ButtonId, ID_MAX_LEN, InvalidId};
use crate::page::Placement;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NamespaceError {
    #[error("expected a single template name segment with room for a local id")]
    InvalidName,
    #[error(transparent)]
    InvalidId(#[from] InvalidId),
    #[error("template cannot define {0}")]
    UnsupportedSection(&'static str),
    #[error("buttons/{button}: template {field} must be a SHA-256 asset hash")]
    AssetRequiresHash {
        button: ButtonId,
        field: &'static str,
    },
    #[error("template key {key:?} does not match id {id:?}")]
    IdMismatch { key: String, id: String },
}

/// Prefix all local IDs with `tpl.<name>.`, including references in unapplied edits.
/// Connector calls and state paths belong to the host. Use [`Config::validate`]
/// for cross-reference and layout checks.
pub fn namespace(config: &Config, name: &str) -> Result<Config, NamespaceError> {
    // A dotted name could capture another template's dotted local IDs.
    if name.len() > ID_MAX_LEN - "tpl..x".len()
        || name.contains('.')
        || ButtonId::new(name).is_err()
    {
        return Err(NamespaceError::InvalidName);
    }
    let Config {
        buttons,
        pages,
        profiles,
        contexts,
        machines,
        connectors,
        app_aliases,
        surfaces,
        templates,
        template_locks,
    } = config;
    for (section, empty) in [
        ("machines", machines.is_empty()),
        ("connectors", connectors.is_empty()),
        ("app_aliases", app_aliases.is_empty()),
        ("surfaces", surfaces.is_empty()),
        ("templates", templates.is_empty()),
        ("template_locks", template_locks.is_empty()),
    ] {
        if !empty {
            return Err(NamespaceError::UnsupportedSection(section));
        }
    }
    check_assets(config)?;

    let mut out = Config {
        buttons: buttons.clone(),
        pages: pages.clone(),
        profiles: profiles.clone(),
        contexts: contexts.clone(),
        ..Config::default()
    };
    rekey(name, &mut out.buttons, |b| Some(&mut b.id))?;
    rekey(name, &mut out.pages, |p| Some(&mut p.id))?;
    rekey(name, &mut out.profiles, |p| Some(&mut p.id))?;
    rekey(name, &mut out.contexts, |c| Some(&mut c.id))?;
    for button in out.buttons.values_mut() {
        navigation(name, &mut button.actions, &mut button.variants)?;
    }
    for page in out.pages.values_mut() {
        placements(name, &mut page.placements)?;
    }
    for profile in out.profiles.values_mut() {
        for parent in &mut profile.extends {
            qualify(name, parent)?;
        }
        qualify(name, &mut profile.home)?;
        for page in profile.pages.iter_mut().chain(&mut profile.dock) {
            qualify(name, page)?;
        }
        let edits = &mut profile.overrides;
        rekey(name, &mut edits.buttons, |_| None)?;
        rekey(name, &mut edits.pages, |_| None)?;
        for edit in edits.buttons.values_mut() {
            navigation(
                name,
                edit.actions.as_deref_mut().unwrap_or_default(),
                edit.variants.as_deref_mut().unwrap_or_default(),
            )?;
        }
        for edit in edits.pages.values_mut() {
            if let Some(items) = &mut edit.placements {
                placements(name, items)?;
            }
        }
    }
    for context in out.contexts.values_mut() {
        qualify(name, &mut context.profile)?;
    }
    Ok(out)
}

fn qualify<T: AsRef<str> + TryFrom<String, Error = InvalidId>>(
    name: &str,
    id: &mut T,
) -> Result<(), InvalidId> {
    *id = T::try_from(format!("tpl.{name}.{}", id.as_ref()))?;
    Ok(())
}

// Definitions repeat the key in `id`; overlay entries have only the key.
fn rekey<K, V>(
    name: &str,
    map: &mut BTreeMap<K, V>,
    definition_id: impl Fn(&mut V) -> Option<&mut K>,
) -> Result<(), NamespaceError>
where
    K: Ord + Clone + AsRef<str> + TryFrom<String, Error = InvalidId>,
{
    for (mut key, mut value) in std::mem::take(map) {
        let id = definition_id(&mut value);
        if let Some(id) = &id
            && **id != key
        {
            return Err(NamespaceError::IdMismatch {
                key: key.as_ref().to_owned(),
                id: id.as_ref().to_owned(),
            });
        }
        qualify(name, &mut key)?;
        if let Some(id) = id {
            id.clone_from(&key);
        }
        map.insert(key, value);
    }
    Ok(())
}

fn navigation(
    name: &str,
    actions: &mut [ActionStep],
    variants: &mut [Variant],
) -> Result<(), InvalidId> {
    for step in actions
        .iter_mut()
        .chain(variants.iter_mut().flat_map(|v| &mut v.actions))
    {
        if let ActionStep::Navigate { navigate } = step {
            qualify(name, navigate)?;
        }
    }
    Ok(())
}

fn placements(name: &str, items: &mut [Placement]) -> Result<(), InvalidId> {
    for item in items {
        qualify(name, &mut item.button)?;
    }
    Ok(())
}

fn check_assets(config: &Config) -> Result<(), NamespaceError> {
    let icons = config
        .buttons
        .iter()
        .filter_map(|(id, b)| Some((id, b.icon.as_ref()?)))
        .chain(config.profiles.values().flat_map(|p| p.overrides.icons()));
    for (button, icon) in icons {
        if let Icon::Asset(asset) = icon
            && !matches!(asset, AssetRef::Hash { .. })
        {
            return Err(NamespaceError::AssetRequiresHash {
                button: button.clone(),
                field: "icon",
            });
        }
    }
    // Only the sound in audio.play is an asset parameter in the current model.
    for (button, call) in config.invocations() {
        if call.action == "audio.play"
            && !matches!(
                call.params.get("sound").map(AssetRef::deserialize),
                Some(Ok(AssetRef::Hash { .. }))
            )
        {
            return Err(NamespaceError::AssetRequiresHash {
                button: button.clone(),
                field: "sound",
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
