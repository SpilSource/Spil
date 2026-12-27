use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use spil_model::condition::StateLookup;
use spil_model::config::Config;
use spil_model::id::{ContextId, PageId, ProfileId};
use spil_model::profile::Profile;
use spil_protocol::state::{StatePath, StateValue};

const HISTORY_LIMIT: usize = 64;

/// Normalize a surface snapshot once before evaluating contexts and button conditions.
pub(crate) fn normalize(config: &Config, state: &mut BTreeMap<StatePath, StateValue>) {
    if config.app_aliases.is_empty() {
        return;
    }
    for (path, entry) in state {
        if path.key() == "focused_app"
            && let StateValue::Known(value) = entry
            && let Some(raw) = value.as_str()
            && let Some(name) = config.app_aliases.normalize(raw)
            && name != raw
        {
            *value = name.into();
        }
    }
}

fn permitted(allowed: &BTreeSet<String>, profile: &ProfileId) -> bool {
    allowed.is_empty() || allowed.contains(profile.as_str())
}

#[derive(Debug)]
struct Candidate {
    context: ContextId,
    profile: ProfileId,
    since: Instant,
    ready: bool,
}

/// One surface's navigation through a validated, flattened configuration.
#[derive(Debug)]
pub(crate) struct Navigation {
    allowed: BTreeSet<String>,
    auto: bool,
    defer: bool,
    pinned: bool,
    candidate: Option<Candidate>,
    profile: ProfileId,
    page: PageId,
    // Home is implicit so even an overflowing stack always leads back to it.
    history: VecDeque<PageId>,
}

impl Navigation {
    pub(crate) fn settings(&mut self, auto: bool, defer: bool) {
        self.auto = auto;
        self.defer = defer;
        if !auto {
            self.candidate = None;
        }
    }

    pub(crate) fn deadline(&self, config: &Config) -> Option<Instant> {
        let candidate = self.candidate.as_ref().filter(|c| !c.ready)?;
        let delay = config.contexts.get(&candidate.context)?.debounce_ms;
        Some(candidate.since + Duration::from_millis(delay.into()))
    }
    pub(crate) fn new(
        config: &Config,
        allowed: &[String],
        preferred: Option<&str>,
        auto: bool,
        defer: bool,
    ) -> Option<Self> {
        let allowed = allowed.iter().cloned().collect();
        let profile = config
            .profiles
            .values()
            .filter(|profile| permitted(&allowed, &profile.id))
            .min_by_key(|profile| Some(profile.id.as_str()) != preferred)?;
        Some(Self {
            allowed,
            auto,
            defer,
            pinned: false,
            candidate: None,
            profile: profile.id.clone(),
            page: profile.home.clone(),
            history: VecDeque::new(),
        })
    }

    /// Call on state changes and timer ticks: a quiet snapshot can still settle.
    pub(crate) fn update(&mut self, config: &Config, state: &impl StateLookup, now: Instant) {
        if !self.auto || self.pinned {
            return;
        }

        // min_by_key keeps the first tie in context ID order. A winner targeting
        // the current profile must still outrank all other matching contexts.
        let winner = config
            .contexts
            .values()
            .filter(|c| permitted(&self.allowed, &c.profile))
            .filter(|c| {
                config.profiles.contains_key(&c.profile) && c.when.evaluate(state).is_active()
            })
            .min_by_key(|c| Reverse(c.priority));
        let Some(winner) = winner.filter(|c| c.profile != self.profile) else {
            self.candidate = None;
            return;
        };

        self.candidate
            .take_if(|c| c.context != winner.id || c.profile != winner.profile);
        let candidate = self.candidate.get_or_insert_with(|| Candidate {
            context: winner.id.clone(),
            profile: winner.profile.clone(),
            since: now,
            ready: false,
        });
        candidate.ready = now.saturating_duration_since(candidate.since)
            >= Duration::from_millis(winner.debounce_ms.into());
        if candidate.ready
            && (!self.defer
                || config
                    .profiles
                    .get(&self.profile)
                    .is_none_or(|profile| self.page == profile.home))
        {
            self.home(config);
        }
    }

    pub(crate) fn pin(&mut self, config: &Config, id: Option<&str>) -> bool {
        let Some(id) = id else {
            self.pinned = false;
            return true;
        };
        let Some(profile) = config.profiles.values().find(|p| p.id.as_str() == id) else {
            return false;
        };
        if !permitted(&self.allowed, &profile.id) {
            return false;
        }
        self.pinned = true;
        self.candidate = None;
        if self.profile != profile.id {
            self.enter(profile);
        }
        true
    }

    fn enter(&mut self, profile: &Profile) {
        self.profile.clone_from(&profile.id);
        self.page.clone_from(&profile.home);
        self.history.clear();
    }

    pub(crate) fn navigate(&mut self, config: &Config, page: &PageId) -> bool {
        let Some(profile) = config.profiles.get(&self.profile) else {
            return false;
        };
        if page == &profile.home {
            self.home(config);
            return true;
        }
        if !profile.pages.contains(page) || !config.pages.contains_key(page) {
            return false;
        }
        if self.page != *page {
            if self.page != profile.home {
                if self.history.len() == HISTORY_LIMIT {
                    self.history.pop_front();
                }
                self.history.push_back(self.page.clone());
            }
            self.page.clone_from(page);
        }
        true
    }

    pub(crate) fn back(&mut self, config: &Config) {
        if let Some(page) = self.history.pop_back() {
            self.page = page;
        } else {
            self.home(config);
        }
    }

    pub(crate) fn home(&mut self, config: &Config) {
        let target = self
            .candidate
            .take_if(|c| c.ready)
            .and_then(|c| config.profiles.get(&c.profile))
            .or_else(|| config.profiles.get(&self.profile));
        if let Some(profile) = target {
            self.enter(profile);
        }
    }

    pub(crate) fn profile(&self) -> &ProfileId {
        &self.profile
    }

    pub(crate) fn page(&self) -> &PageId {
        &self.page
    }

    pub(crate) fn pending(&self) -> Option<&ProfileId> {
        self.candidate
            .as_ref()
            .filter(|c| c.ready)
            .map(|c| &c.profile)
    }

    pub(crate) fn pinned(&self) -> bool {
        self.pinned
    }
}

#[cfg(test)]
#[path = "navigation/tests.rs"]
mod tests;
