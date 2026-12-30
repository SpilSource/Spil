use std::collections::{BTreeMap, BTreeSet};

use super::error::{Target, ValidationError, ValidationKind};
use super::model::Config;
use crate::button::{ActionStep, Button};
use crate::connector::ConnectorError;
use crate::id::{PageId, ProfileId};
use crate::page::{Cell, Page};

impl Config {
    /// Checks cross-references, id/key agreement, extends cycles and page layouts.
    ///
    /// Reports every problem found rather than stopping at the first.
    pub fn validate(&self) -> Result<(), Vec<ValidationError>> {
        let mut errors = self.validate_connectors().err().unwrap_or_default();
        self.check_keys(&mut errors);
        if self.templates.keys().ne(self.template_locks.keys())
            || self.templates.iter().any(|(name, link)| {
                name.contains('.')
                    || name.parse::<ProfileId>().is_err()
                    || link.source.is_empty()
                    || link.source.len() > 2048
                    || link.source.contains(char::is_control)
                    || !self
                        .template_locks
                        .get(name)
                        .is_some_and(|pin| pin.matches(name))
            })
        {
            errors.push(ValidationError {
                location: "templates.yaml".into(),
                kind: ValidationKind::TemplateLock,
            });
        }
        if let Err(issues) = self.surfaces.validate(self) {
            errors.extend(issues)
        }
        for (key, button) in &self.buttons {
            self.check_button(key.as_str(), button, &mut errors);
        }
        for (key, page) in &self.pages {
            self.check_page(key.as_str(), page, &mut errors);
        }
        for (key, profile) in &self.profiles {
            let at = format!("profiles/{key}");
            let page = |field: String, id: &PageId| self.check_page_ref(&at, field, id);
            errors.extend(page("home".into(), &profile.home));
            for (i, id) in profile.pages.iter().enumerate() {
                errors.extend(page(format!("pages[{i}]"), id));
            }
            errors.extend(profile.dock.as_ref().and_then(|id| page("dock".into(), id)));
            for (i, id) in profile.extends.iter().enumerate() {
                if !self.profiles.contains_key(id) {
                    errors.push(unknown(
                        &at,
                        format!("extends[{i}]"),
                        Target::Profile,
                        id.as_str(),
                    ));
                }
            }
        }
        errors.extend(self.extends_cycles());
        for (key, context) in &self.contexts {
            if !self.profiles.contains_key(&context.profile) {
                errors.push(unknown(
                    &format!("contexts/{key}"),
                    "profile".into(),
                    Target::Profile,
                    context.profile.as_str(),
                ));
            }
        }
        // Avoid repeating a broken base reference for every child in the tree.
        if errors.is_empty() {
            for id in self.profiles.keys() {
                if let Err(error) = crate::profile::flatten(self, id) {
                    errors.push(ValidationError {
                        location: format!("profiles/{id}"),
                        kind: error.into(),
                    });
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Also used before rendering a plan, which can include invalid drafts.
    pub fn validate_connectors(&self) -> Result<(), Vec<ValidationError>> {
        if self.connectors.is_empty() {
            return Ok(());
        }
        let mut errors = Vec::new();
        let mut reserved = BTreeSet::from(["mock", "pc", "obs"]);
        for group in self.machines.values() {
            reserved.insert(group.id.as_str());
            reserved.extend(group.members.iter().map(String::as_str));
        }
        for (key, connector) in &self.connectors {
            let location = format!("connectors/{key}");
            if reserved.contains(key.as_str()) {
                errors.push(ValidationError {
                    location: location.clone(),
                    kind: ConnectorError::ReservedId.into(),
                });
            }
            if let Err(error) = connector.validate() {
                errors.push(ValidationError {
                    location,
                    kind: error.into(),
                });
            }
        }
        let mut check = |kind: &str, id: &str, call: &crate::button::Invoke| {
            if let Some(connector) = self.connectors.get(&call.connector)
                && let Err(error) = connector.validate_call(call)
            {
                errors.push(ValidationError {
                    location: format!("{kind}/{id}"),
                    kind: error.into(),
                });
            }
        };
        for (id, button) in &self.buttons {
            for step in button.all_steps() {
                if let ActionStep::Invoke(call) = step {
                    check("buttons", id.as_str(), call);
                }
            }
        }
        for (id, profile) in &self.profiles {
            for (_, call) in profile.overrides.invocations() {
                check("profiles", id.as_str(), call);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    fn check_keys(&self, errors: &mut Vec<ValidationError>) {
        let mut check = |kind: &str, key: &str, id: &str| {
            if key != id {
                errors.push(ValidationError {
                    location: format!("{kind}/{key}"),
                    kind: ValidationKind::IdMismatch {
                        key: key.into(),
                        id: id.into(),
                    },
                });
            }
        };
        for (key, v) in &self.buttons {
            check("buttons", key.as_str(), v.id.as_str());
        }
        for (key, v) in &self.pages {
            check("pages", key.as_str(), v.id.as_str());
        }
        for (key, v) in &self.profiles {
            check("profiles", key.as_str(), v.id.as_str());
        }
        for (key, v) in &self.contexts {
            check("contexts", key.as_str(), v.id.as_str());
        }
        for (key, v) in &self.machines {
            check("machines", key.as_str(), v.id.as_str());
        }
        for (key, v) in &self.connectors {
            check("connectors", key.as_str(), v.id().as_str());
        }
    }

    fn check_page_ref(&self, at: &str, field: String, id: &PageId) -> Option<ValidationError> {
        (!self.pages.contains_key(id)).then(|| unknown(at, field, Target::Page, id.as_str()))
    }

    fn check_button(&self, key: &str, button: &Button, errors: &mut Vec<ValidationError>) {
        let at = format!("buttons/{key}");
        let mut steps = |prefix: &str, actions: &[ActionStep]| {
            for (i, step) in actions.iter().enumerate() {
                if let ActionStep::Navigate { navigate } = step {
                    errors.extend(self.check_page_ref(
                        &at,
                        format!("{prefix}action {i} navigate"),
                        navigate,
                    ));
                }
            }
        };
        steps("", &button.actions);
        for (v, variant) in button.variants.iter().enumerate() {
            steps(&format!("variant {v} "), &variant.actions);
        }
    }

    fn check_page(&self, key: &str, page: &Page, errors: &mut Vec<ValidationError>) {
        let at = format!("pages/{key}");
        let mut occupied: BTreeMap<Cell, usize> = BTreeMap::new();
        for (index, placement) in page.placements.iter().enumerate() {
            if !self.buttons.contains_key(&placement.button) {
                errors.push(unknown(
                    &at,
                    format!("placement {index}"),
                    Target::Button,
                    placement.button.as_str(),
                ));
            }
            if let Some(grid) = page.grid.filter(|grid| !grid.contains(placement.at)) {
                errors.push(ValidationError {
                    location: at.clone(),
                    kind: ValidationKind::OutOfGrid {
                        index,
                        cell: placement.at,
                        grid,
                    },
                });
            }
            if let Some(&first) = occupied.get(&placement.at) {
                errors.push(ValidationError {
                    location: at.clone(),
                    kind: ValidationKind::OverlappingCells {
                        first,
                        second: index,
                        cell: placement.at,
                    },
                });
            } else {
                occupied.insert(placement.at, index);
            }
        }
    }

    /// Iterative depth-first search; each back edge closes exactly one reported cycle.
    fn extends_cycles(&self) -> Vec<ValidationError> {
        let mut finished: BTreeSet<&ProfileId> = BTreeSet::new();
        let mut cycles = Vec::new();
        for root in self.profiles.keys() {
            if finished.contains(root) {
                continue;
            }
            let mut path: Vec<(&ProfileId, usize)> = vec![(root, 0)];
            while let Some(&(node, next)) = path.last() {
                let parents = self
                    .profiles
                    .get(node)
                    .map_or(&[][..], |p| p.extends.as_slice());
                let Some(parent) = parents.get(next) else {
                    finished.insert(node);
                    path.pop();
                    continue;
                };
                if let Some(top) = path.last_mut() {
                    top.1 += 1;
                }
                if !self.profiles.contains_key(parent) || finished.contains(parent) {
                    continue;
                }
                match path.iter().position(|(n, _)| *n == parent) {
                    Some(start) => {
                        let ids: Vec<ProfileId> =
                            path[start..].iter().map(|(n, _)| (*n).clone()).collect();
                        cycles.push(cycle_error(ids));
                    }
                    None => path.push((parent, 0)),
                }
            }
        }
        cycles
    }
}

fn cycle_error(mut ids: Vec<ProfileId>) -> ValidationError {
    let smallest = ids
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.cmp(b.1))
        .map_or(0, |(i, _)| i);
    ids.rotate_left(smallest);
    let location = format!("profiles/{}", ids[0]);
    ids.push(ids[0].clone());
    ValidationError {
        location,
        kind: ValidationKind::ExtendsCycle(ids),
    }
}

fn unknown(at: &str, field: String, target: Target, id: &str) -> ValidationError {
    ValidationError {
        location: at.to_owned(),
        kind: ValidationKind::UnknownReference {
            field,
            target,
            id: id.to_owned(),
        },
    }
}
