//! A configured surface owns its navigation and gestures, never the underlying state.
mod execution;
mod navigation;
mod render;
mod scheduler;
mod snapshot;

use std::{collections::BTreeMap, sync::Arc, time::Instant};

use spil_model::{
    asset::{AssetHash, AssetRef},
    button::{ActionStep, Icon},
    config::Config,
    id::ButtonId,
    profile::flatten,
};
use spil_protocol::{
    ControlContent, StateSnapshot,
    methods::{LayoutInfo, LayoutSelect},
    render::Activity,
};
use tokio::sync::{mpsc, watch};

use crate::{AppState, api::devices::DeviceInfo, config::Revision};
pub(crate) use execution::test;
use navigation::Navigation;
use render::Frame;
pub(crate) use scheduler::Scheduler;
use snapshot::Snapshot;

pub(crate) enum Change {
    Reset,
    State,
    Select(LayoutSelect),
    Step(ActionStep),
    Activity(ButtonId, Activity),
}

pub(crate) struct Update {
    pub reset: bool,
    pub cancel: bool,
    pub info: Option<LayoutInfo>,
}

pub(crate) struct Layout {
    device: DeviceInfo,
    revision: watch::Receiver<Arc<Revision>>,
    groups: Option<watch::Receiver<u64>>,
    connectors: watch::Receiver<u64>,
    current: Arc<Revision>,
    view: Config,
    nav: Option<Navigation>,
    auto: bool,
    defer: bool,
    snapshot: Snapshot,
    frame: Option<Frame>,
    activities: BTreeMap<ButtonId, Activity>,
    feedback_until: BTreeMap<ButtonId, Instant>,
    send: mpsc::Sender<Change>,
    jobs: mpsc::Receiver<Change>,
}

// A legacy Studio, PC or soundboard grant cannot implicitly authorize a custom deck.
fn permitted(device: &DeviceInfo, id: &str) -> bool {
    device.profiles.is_empty()
        || (!matches!(id, "studio" | "pc" | "audio") && device.profiles.iter().any(|p| p == id))
}

pub(crate) fn can_view_icon(config: &Config, device: &DeviceInfo, hash: AssetHash) -> bool {
    config.profiles.keys()
        .filter(|id| permitted(device, id.as_str()))
        .any(|id| {
            let Ok(view) = flatten(config, id) else { return false };
            view.buttons.values().any(|button| {
                render::allowed(device, &button.id)
                    && matches!(&button.icon, Some(Icon::Asset(AssetRef::Hash { asset })) if *asset == hash)
            })
        })
}

impl Layout {
    pub(crate) fn new(hub: &AppState, device: DeviceInfo) -> Option<Self> {
        let revision = hub.config.as_ref()?.active.subscribe();
        let connectors = hub.config.as_ref()?.connectors.changes();
        let current = revision.borrow().clone();
        let groups = hub.pc.as_ref().map(|pc| pc.group_changes());
        let (send, jobs) = mpsc::channel(128);
        Some(Self {
            device,
            revision,
            current,
            groups,
            connectors,
            view: Config::default(),
            nav: None,
            auto: false,
            defer: true,
            snapshot: Snapshot::default(),
            frame: None,
            activities: BTreeMap::new(),
            feedback_until: BTreeMap::new(),
            send,
            jobs,
        })
    }

    pub(crate) async fn wait(layout: &mut Option<Self>) -> Option<Change> {
        let Some(layout) = layout else {
            return std::future::pending().await;
        };
        let deadline = layout
            .nav
            .as_ref()
            .and_then(|n| n.deadline(&layout.current.config))
            .into_iter()
            .chain(layout.feedback_until.values().copied())
            .min();
        tokio::select! {
            result=layout.revision.changed()=>result.ok().map(|()|Change::State),
            result=layout.connectors.changed()=>result.ok().map(|()|Change::State),
            result=async {match &mut layout.groups {
                Some(receiver)=>receiver.changed().await,
                None=>std::future::pending().await,
            }}=>result.ok().map(|()|Change::State),
            ()=async {match deadline {
                Some(time)=>tokio::time::sleep_until(time.into()).await,
                None=>std::future::pending().await,
            }}=>Some(Change::State),
            job=layout.jobs.recv()=>job,
        }
    }

    fn select(&mut self, change: Change) {
        let Some(nav) = &mut self.nav else { return };
        let config = &self.current.config;
        match change {
            Change::Select(LayoutSelect::Pin { profile }) => {
                nav.pin(config, profile.as_deref());
            }
            Change::Select(LayoutSelect::Settings { auto, defer }) => {
                self.auto = auto;
                self.defer = defer;
                nav.settings(auto, defer);
            }
            Change::Select(LayoutSelect::Back) | Change::Step(ActionStep::Back) => nav.back(config),
            Change::Select(LayoutSelect::Home) | Change::Step(ActionStep::Home) => nav.home(config),
            Change::Step(ActionStep::Navigate { navigate }) => {
                nav.navigate(&self.view, &navigate);
            }
            Change::Activity(id, activity) => {
                if matches!(activity, Activity::Done | Activity::Failed) {
                    let until = Instant::now() + std::time::Duration::from_millis(1200);
                    self.feedback_until.insert(id.clone(), until);
                } else {
                    self.feedback_until.remove(&id);
                }
                self.activities.insert(id, activity);
            }
            _ => {}
        }
    }

    pub(crate) async fn refresh(
        &mut self,
        hub: &AppState,
        studio: &StateSnapshot,
        change: Change,
    ) -> Update {
        let revision = self.revision.borrow_and_update().clone();
        let reload = self.frame.is_none() || revision.id != self.current.id;
        let reset = reload || matches!(change, Change::Reset);
        let snapshot = Snapshot::capture(hub, &revision.config, studio).await;
        let cancel = snapshot != self.snapshot;
        self.snapshot = snapshot;
        if reload {
            let pinned = self.nav.as_ref().is_some_and(Navigation::pinned);
            let preferred = self.nav.as_ref().map(|n| n.profile().as_str());
            let allowed: Vec<_> = revision
                .config
                .profiles
                .keys()
                .filter(|id| permitted(&self.device, id.as_str()))
                .map(ToString::to_string)
                .collect();
            let mut next = if allowed.is_empty() {
                None
            } else {
                Navigation::new(&revision.config, &allowed, preferred, self.auto, self.defer)
            };
            if pinned && let Some(n) = &mut next {
                n.pin(&revision.config, preferred);
            }
            self.nav = next;
            self.current = revision;
        } else {
            self.select(change);
        }
        let now = Instant::now();
        self.feedback_until.retain(|id, until| {
            if *until <= now {
                self.activities.remove(id);
            }
            *until > now
        });
        if let Some(nav) = &mut self.nav {
            nav.update(&self.current.config, &self.snapshot.values, now);
        }
        let switched = self.nav.as_ref().map(|n| n.profile().as_str())
            != self
                .frame
                .as_ref()
                .map(|f| f.info.profile.as_str())
                .filter(|id| !id.is_empty());
        if reload || switched {
            // Closing the old receiver stops delayed and queued steps from the old profile.
            (self.send, self.jobs) = mpsc::channel(128);
            self.activities.clear();
            self.feedback_until.clear();
            self.view = self
                .nav
                .as_ref()
                .and_then(|n| flatten(&self.current.config, n.profile()).ok())
                .unwrap_or_else(|| self.current.config.clone());
        }
        let frame = Frame::build(
            &self.view,
            self.nav.as_ref(),
            &self.device,
            &self.snapshot,
            &self.activities,
            self.auto,
            self.defer,
        );
        let changed = reset || self.frame.as_ref().is_none_or(|old| old.info != frame.info);
        let moved = self
            .frame
            .as_ref()
            .is_some_and(|old| old.info.page != frame.info.page);
        let update = Update {
            reset: reset || switched || moved,
            cancel,
            info: changed.then(|| frame.info.clone()),
        };
        self.frame = Some(frame);
        update
    }

    pub(crate) fn control(&self, index: usize) -> ControlContent {
        self.frame
            .as_ref()
            .and_then(|f| f.controls.get(&index))
            .cloned()
            .unwrap_or(ControlContent::Clear)
    }
}
