use std::collections::HashSet;

use spil_protocol::render::Activity;
use spil_protocol::{
    ControlContent, ControlId, ControlKind, ControlRender, DisplayTier, ErrorObject, InputEvent,
    InputKind, RenderDiff, StateSnapshot, SurfaceDecl,
};

use crate::state::MAX_SEQUENCE;

pub(super) struct Surface {
    layout: SurfaceDecl,
    pressed: HashSet<ControlId>,
    previous: Vec<ControlContent>,
    seq: u64,
}

impl Surface {
    pub(super) fn new(mut layout: SurfaceDecl) -> Result<Self, ErrorObject> {
        // Bound the pairwise overlap check and the size of the first render.
        let capacity = if layout.kind == "web-layout" {
            512
        } else {
            128
        };
        if !(1..=capacity).contains(&layout.controls.len())
            || layout.id.as_str().is_empty()
            || layout.id.as_str().len() > 128
            || layout.display != DisplayTier::Rich
            || layout.controls.iter().any(|key| {
                key.kind != ControlKind::Button
                    || key.id.as_str().is_empty()
                    || key.id.as_str().len() > 128
            })
        {
            return Err(ErrorObject::invalid_params(
                "expected a rich button surface",
            ));
        }
        layout
            .validate()
            .map_err(|e| ErrorObject::invalid_params(e.to_string()))?;
        layout.controls.sort_by_key(|key| (key.at.row, key.at.col));
        Ok(Self {
            layout,
            pressed: HashSet::new(),
            previous: Vec::new(),
            seq: 0,
        })
    }

    pub(super) fn update(&mut self, layout: SurfaceDecl) -> bool {
        if layout.id != self.layout.id || layout.kind != self.layout.kind {
            return false;
        }
        let Ok(mut next) = Self::new(layout) else {
            return false;
        };
        next.seq = self.seq;
        *self = next;
        true
    }

    pub(super) fn pc(&self) -> bool {
        self.layout.kind == "web-pc"
    }

    pub(super) fn configured(&self) -> bool {
        self.layout.kind == "web-layout"
    }

    pub(super) fn reset(&mut self) {
        self.pressed.clear();
        self.previous.clear();
    }

    pub(super) fn cancel_presses(&mut self) {
        self.pressed.clear();
    }

    pub(super) fn input(&mut self, input: InputEvent) -> Option<usize> {
        if input.surface != self.layout.id {
            return None;
        }
        let index = self
            .layout
            .controls
            .iter()
            .position(|key| key.id == input.control)?;
        match input.event {
            InputKind::Down => {
                self.pressed.insert(input.control);
                None
            }
            InputKind::Up if self.pressed.remove(&input.control) => Some(index),
            _ => None,
        }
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
