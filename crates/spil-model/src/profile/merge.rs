//! Resolve a profile's inherited layout and bindings without modifying authored data.

use std::collections::{BTreeMap, BTreeSet};

use super::Profile;
use crate::button::ActionStep;
use crate::config::Config;
use crate::id::{ButtonId, PageId, ProfileId};
use crate::page::{Cell, GridSize};

mod overlay;
pub use overlay::ProfileOverlay;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MergeError {
    #[error("unknown profile \"{0}\"")]
    UnknownProfile(ProfileId),
    #[error("extends cycle at profile \"{0}\"")]
    Cycle(ProfileId),
    #[error("unknown or removed page \"{0}\"")]
    UnknownPage(PageId),
    #[error("unknown or removed button \"{0}\"")]
    UnknownButton(ButtonId),
    #[error("page \"{0}\" is not a member or dock of this profile")]
    NonMember(PageId),
    #[error("cannot remove home page \"{0}\"")]
    RemoveHome(PageId),
    #[error("cannot remove dock page \"{0}\"")]
    RemoveDock(PageId),
    #[error("pages/{0}: remove cannot be combined with edits")]
    MixedPageRemoval(PageId),
    #[error("buttons/{0}: remove cannot be combined with edits")]
    MixedButtonRemoval(ButtonId),
    #[error("pages/{page}: placement {index} references unknown or removed button \"{button}\"")]
    InvalidPlacement {
        page: PageId,
        index: usize,
        button: ButtonId,
    },
    #[error("pages/{page}: placement {index} at ({}, {}) is outside the {}x{} grid", .cell.col, .cell.row, .grid.cols, .grid.rows)]
    OutOfGrid {
        page: PageId,
        index: usize,
        cell: Cell,
        grid: GridSize,
    },
    #[error("pages/{page}: placements {first} and {second} both use cell ({}, {})", .cell.col, .cell.row)]
    OverlappingCells {
        page: PageId,
        first: usize,
        second: usize,
        cell: Cell,
    },
    #[error("buttons/{button}: cannot navigate to \"{page}\" outside this profile")]
    InvalidNavigation { button: ButtonId, page: PageId },
}

/// Build a runtime view for `id`. Its `pages` are the navigable members in first-seen
/// order. The page map also contains the effective dock; only placed buttons survive.
/// Always switch profiles from the original config, not from another runtime view.
pub fn flatten(config: &Config, id: &ProfileId) -> Result<Config, MergeError> {
    let layers = linearize(config, id)?;
    let mut view = config.clone();
    let profile = view
        .profiles
        .get_mut(id)
        .ok_or_else(|| MergeError::UnknownProfile(id.clone()))?;
    profile.extends.clear();
    profile.overrides = ProfileOverlay::default();
    profile.pages.clear();
    profile.dock = None;
    let mut members = BTreeSet::new();
    for layer in layers {
        // Respect an explicitly positioned home, including on an already flattened view.
        let implicit_home = (!layer.pages.contains(&layer.home)).then_some(&layer.home);
        for page in implicit_home.into_iter().chain(&layer.pages) {
            if !view.pages.contains_key(page) {
                return Err(MergeError::UnknownPage(page.clone()));
            }
            if members.insert(page.clone()) {
                profile.pages.push(page.clone());
            }
        }
        if let Some(dock) = &layer.dock {
            if !view.pages.contains_key(dock) {
                return Err(MergeError::UnknownPage(dock.clone()));
            }
            profile.dock = Some(dock.clone());
        }
        layer.overrides.apply(
            &mut view.buttons,
            &mut view.pages,
            &mut members,
            &layer.home,
            profile.dock.as_ref(),
        )?;
    }
    profile.pages.retain(|page| members.contains(page));
    view.pages
        .retain(|page, _| members.contains(page) || Some(page) == profile.dock.as_ref());
    check_effective(&mut view, &members)?;
    Ok(view)
}

// Iterative postorder keeps deep chains off the call stack. Shared ancestors
// must not replay their patches over edits made by an earlier branch.
fn linearize<'a>(config: &'a Config, id: &'a ProfileId) -> Result<Vec<&'a Profile>, MergeError> {
    let mut layers = Vec::new();
    let mut active = BTreeSet::new();
    let mut done = BTreeSet::new();
    let mut stack = vec![(id, false)];
    while let Some((id, leaving)) = stack.pop() {
        if done.contains(id) {
            continue;
        }
        let profile = config
            .profiles
            .get(id)
            .ok_or_else(|| MergeError::UnknownProfile(id.clone()))?;
        if leaving {
            active.remove(id);
            done.insert(id);
            layers.push(profile);
        } else {
            if !active.insert(id) {
                return Err(MergeError::Cycle(id.clone()));
            }
            stack.push((id, true));
            stack.extend(profile.extends.iter().rev().map(|base| (base, false)));
        }
    }
    Ok(layers)
}

fn check_effective(view: &mut Config, members: &BTreeSet<PageId>) -> Result<(), MergeError> {
    let mut placed = BTreeSet::new();
    for (page, layout) in &view.pages {
        let mut occupied = BTreeMap::new();
        for (index, placement) in layout.placements.iter().enumerate() {
            let cell = placement.at;
            if let Some(grid) = layout.grid.filter(|grid| !grid.contains(cell)) {
                return Err(MergeError::OutOfGrid {
                    page: page.clone(),
                    index,
                    cell,
                    grid,
                });
            }
            if let Some(first) = occupied.insert(cell, index) {
                return Err(MergeError::OverlappingCells {
                    page: page.clone(),
                    first,
                    second: index,
                    cell,
                });
            }
            if !view.buttons.contains_key(&placement.button) {
                return Err(MergeError::InvalidPlacement {
                    page: page.clone(),
                    index,
                    button: placement.button.clone(),
                });
            }
            placed.insert(&placement.button);
        }
    }
    view.buttons.retain(|id, _| placed.contains(id));
    for (id, button) in &view.buttons {
        for step in button.all_steps() {
            if let ActionStep::Navigate { navigate } = step
                && !members.contains(navigate)
            {
                return Err(MergeError::InvalidNavigation {
                    button: id.clone(),
                    page: navigate.clone(),
                });
            }
        }
    }
    Ok(())
}
