use std::collections::BTreeMap;

use spil_model::{
    asset::AssetRef,
    button::{Button, Icon},
    config::Config,
    id::ButtonId,
    page::{GridSize, Page},
    profile::UnavailableStyle,
};
use spil_protocol::{
    ControlContent, RichButton,
    methods::LayoutInfo,
    render::{Activity, Tone},
};

use super::{navigation::Navigation, snapshot::Snapshot};
use crate::api::devices::DeviceInfo;

pub(super) struct Frame {
    pub info: LayoutInfo,
    pub bindings: BTreeMap<usize, ButtonId>,
    pub controls: BTreeMap<usize, ControlContent>,
    pub sheets: usize,
    pub more: Option<usize>,
}

fn dimensions(page: &Page) -> GridSize {
    let size = page.grid.unwrap_or_else(|| {
        let mut size = GridSize { cols: 1, rows: 1 };
        for item in &page.placements {
            size.cols = size.cols.max(item.at.col.saturating_add(1));
            size.rows = size.rows.max(item.at.row.saturating_add(1));
        }
        size
    });
    GridSize {
        cols: size.cols.clamp(1, 16),
        rows: size.rows.clamp(1, 16),
    }
}

pub(crate) fn allowed(device: &DeviceInfo, id: &ButtonId) -> bool {
    device.buttons.is_empty() || device.buttons.iter().any(|b| b == id.as_str())
}

fn rich(button: &Button, state: &Snapshot, available: bool, activity: Activity) -> RichButton {
    let active = button
        .active_when
        .as_ref()
        .is_some_and(|c| c.evaluate(&state.values).is_active());
    RichButton {
        label: button
            .label
            .as_ref()
            .map_or_else(|| button.id.to_string(), |l| l.render(&state.values)),
        icon: match &button.icon {
            Some(Icon::Glyph(name)) => Some(name.to_string()),
            Some(Icon::Asset(AssetRef::Hash { asset })) => Some(asset.to_string()),
            _ => None,
        },
        tone: if active {
            Tone::Positive
        } else {
            Tone::Neutral
        },
        active,
        available,
        activity,
    }
}

impl Frame {
    pub(super) fn build(
        config: &Config,
        nav: Option<&Navigation>,
        device: &DeviceInfo,
        snapshot: &Snapshot,
        activities: &BTreeMap<ButtonId, Activity>,
        auto: bool,
        defer: bool,
    ) -> Self {
        let profiles = config
            .profiles
            .keys()
            .filter(|id| super::permitted(device, id.as_str()))
            .map(ToString::to_string)
            .collect();
        let mut frame = Frame {
            info: LayoutInfo {
                profiles,
                auto,
                defer,
                ..LayoutInfo::default()
            },
            bindings: BTreeMap::new(),
            controls: BTreeMap::new(),
            sheets: 1,
            more: None,
        };
        let Some(nav) = nav else { return frame };
        let Some(profile) = config.profiles.get(nav.profile()) else {
            return frame;
        };
        let Some(page) = config.pages.get(nav.page()) else {
            return frame;
        };
        let dock = profile.dock.as_ref().and_then(|id| config.pages.get(id));
        let size = dimensions(page);
        frame.info.profile = profile.id.to_string();
        frame.info.page = page.id.to_string();
        frame.info.title = page.title.clone().unwrap_or_else(|| page.id.to_string());
        frame.info.pending = nav.pending().map(ToString::to_string);
        frame.info.pinned = nav.pinned();
        frame.info.can_back = page.id != profile.home;
        frame.info.cols = size.cols;
        frame.info.rows = size.rows;
        if let Some(bar) = dock {
            let size = dimensions(bar);
            frame.info.dock_cols = size.cols;
            frame.info.dock_rows = size.rows;
        }
        let mut offset = 0;
        for page in std::iter::once(page).chain(dock) {
            let size = dimensions(page);
            for item in &page.placements {
                if !size.contains(item.at) || !allowed(device, &item.button) {
                    continue;
                }
                let Some(button) = config.buttons.get(&item.button) else {
                    continue;
                };
                let index = offset + usize::from(item.at.row * size.cols + item.at.col);
                let available = snapshot.steps(button).is_some();
                if available {
                    frame.bindings.insert(index, item.button.clone());
                } else if profile.unavailable == UnavailableStyle::Hide {
                    continue;
                }
                let activity = activities
                    .get(&item.button)
                    .copied()
                    .unwrap_or(Activity::Idle);
                frame.controls.insert(
                    index,
                    ControlContent::Rich(rich(button, snapshot, available, activity)),
                );
            }
            offset += usize::from(size.rows * size.cols);
        }
        frame
    }
}
