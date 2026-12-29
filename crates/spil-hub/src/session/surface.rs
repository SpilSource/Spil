use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use spil_protocol::render::Activity;
use spil_protocol::{
    ControlContent, ControlId, ControlKind, ControlRender, DisplayTier, ErrorObject, InputEvent,
    InputKind, RenderDiff, StateSnapshot, SurfaceDecl,
};

use crate::state::MAX_SEQUENCE;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Gesture {
    Tap,
    Hold,
    DoubleTap,
    Turn,
    Value,
}

pub(super) struct Surface {
    manifest: bool,
    layout: SurfaceDecl,
    pressed: HashMap<ControlId, Instant>,
    taps: HashMap<ControlId, Instant>,
    previous: Vec<ControlContent>,
    semantic: Vec<ControlContent>,
    seq: u64,
}

impl Surface {
    pub(super) fn new(mut layout: SurfaceDecl, manifest: bool) -> Result<Self, ErrorObject> {
        // Bound the pairwise overlap check and the size of the first render.
        let capacity = if manifest || layout.kind == "web-layout" {
            512
        } else {
            128
        };
        if layout.controls.len() > capacity
            || (!manifest && layout.display != DisplayTier::Rich)
            || (!manifest
                && layout
                    .controls
                    .iter()
                    .any(|key| key.kind != ControlKind::Button))
        {
            return Err(ErrorObject::invalid_params(
                "unsupported surface declaration",
            ));
        }
        layout
            .validate()
            .map_err(|e| ErrorObject::invalid_params(e.to_string()))?;
        layout.controls.sort_by_key(|key| (key.at.row, key.at.col));
        Ok(Self {
            manifest,
            layout,
            pressed: HashMap::new(),
            taps: HashMap::new(),
            previous: Vec::new(),
            semantic: Vec::new(),
            seq: 0,
        })
    }

    pub(super) fn update(&mut self, layout: SurfaceDecl) -> bool {
        if layout.id != self.layout.id || layout.kind != self.layout.kind {
            return false;
        }
        let Ok(mut next) = Self::new(layout, self.manifest) else {
            return false;
        };
        next.seq = self.seq;
        *self = next;
        true
    }

    pub(super) fn pc(&self) -> bool {
        !self.manifest && self.layout.kind == "web-pc"
    }

    pub(super) fn configured(&self) -> bool {
        self.manifest || self.layout.kind == "web-layout"
    }

    pub(super) fn reset(&mut self) {
        self.cancel_presses();
        self.previous.clear();
        self.semantic.clear();
    }

    pub(super) fn cancel_presses(&mut self) {
        self.pressed.clear();
        self.taps.clear();
    }

    pub(super) fn manifest(&self) -> Option<&SurfaceDecl> {
        self.manifest.then_some(&self.layout)
    }

    pub(super) fn input(&mut self, input: InputEvent) -> Option<(usize, Gesture)> {
        if input.surface != self.layout.id {
            return None;
        }
        let index = self
            .layout
            .controls
            .iter()
            .position(|key| key.id == input.control)?;
        match (self.layout.controls[index].kind, input.event) {
            (ControlKind::Encoder, InputKind::Turn { delta }) if delta != 0 => {
                Some((index, Gesture::Turn))
            }
            (ControlKind::Touch | ControlKind::Fader, InputKind::Value { v })
                if (0.0..=1.0).contains(&v) =>
            {
                Some((
                    index,
                    if v == 0.0 {
                        Gesture::Hold
                    } else {
                        Gesture::Value
                    },
                ))
            }
            (ControlKind::Fader, _) => None,
            (_, InputKind::Down) => {
                self.pressed
                    .entry(input.control)
                    .or_insert_with(Instant::now);
                None
            }
            (_, InputKind::Up) => {
                let down = self.pressed.remove(&input.control)?;
                let previous = self.taps.remove(&input.control);
                let gesture = if down.elapsed() >= Duration::from_millis(600) {
                    Gesture::Hold
                } else if previous.is_some_and(|t| t.elapsed() <= Duration::from_millis(300)) {
                    Gesture::DoubleTap
                } else {
                    self.taps.insert(input.control, Instant::now());
                    Gesture::Tap
                };
                Some((index, gesture))
            }
            _ => None,
        }
    }

    pub(super) fn contents(&self) -> &[ControlContent] {
        &self.previous
    }

    pub(super) async fn configured_diff(
        &mut self,
        hub: &crate::AppState,
        layout: &crate::layout::Layout,
        snapshot: &StateSnapshot,
    ) -> Result<Option<RenderDiff>, ErrorObject> {
        let tier = self.layout.display;
        if tier == DisplayTier::Rich {
            return self.render(|index, _, _| layout.control(index), snapshot, None);
        }
        let next: Vec<_> = (0..self.layout.controls.len())
            .map(|i| layout.control(i))
            .collect();
        // Adapt only changes in semantic content, then diff the actual output.
        // E.g. a label change does not cause a second identical LED packet.
        let mut adapted = self.previous.clone();
        adapted.resize(next.len(), ControlContent::Clear);
        let updates: Vec<_> = next
            .iter()
            .enumerate()
            .filter(|(i, c)| self.semantic.get(*i) != Some(*c))
            .map(|(i, c)| (i, c.clone()))
            .collect();
        if updates.is_empty() {
            return Ok(None);
        }
        let convert = move |store: Option<&spil_assets::Store>| -> Result<_, ErrorObject> {
            for (index, content) in updates {
                adapted[index] = super::display::adapt(content, tier, store)?;
            }
            Ok(adapted)
        };
        let adapted = if matches!(tier, DisplayTier::Bitmap { .. }) {
            hub.audio()
                .map_err(|_| super::hub_unavailable())?
                .work(move |audio| Ok(convert(Some(&audio.store))))
                .await
                .map_err(|_| super::hub_unavailable())??
        } else {
            convert(None)?
        };
        self.semantic = next;
        self.render(|i, _, _| adapted[i].clone(), snapshot, None)
    }

    pub(super) fn render(
        &mut self,
        render: impl Fn(usize, &StateSnapshot, Activity) -> ControlContent,
        snapshot: &StateSnapshot,
        action: Option<(usize, Activity)>,
    ) -> Result<Option<RenderDiff>, ErrorObject> {
        let mut controls = Vec::new();
        for (index, key) in self.layout.controls.iter().enumerate() {
            let activity = action
                .filter(|(i, _)| *i == index)
                .map_or(Activity::Idle, |(_, activity)| activity);
            let content = render(index, snapshot, activity);
            if self.previous.get(index) == Some(&content) {
                continue;
            }
            if let Some(old) = self.previous.get_mut(index) {
                *old = content.clone();
            } else {
                self.previous.push(content.clone());
            }
            controls.push(ControlRender {
                control: key.id.clone(),
                content,
            });
        }
        if controls.is_empty() {
            return Ok(None);
        }
        if self.seq == MAX_SEQUENCE {
            return Err(ErrorObject::internal("render stream exhausted"));
        }
        self.seq += 1;
        Ok(Some(RenderDiff {
            surface: self.layout.id.clone(),
            seq: self.seq,
            controls,
        }))
    }
}
