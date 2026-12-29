use std::collections::HashMap;

use anyhow::{Result, ensure};
use spil_protocol::{
    ControlContent, ControlId, DeltaVerdict, DisplayTier, RenderDiff, SequenceTracker, SurfaceDecl,
};

#[derive(Default)]
pub(super) struct Screen {
    pub(super) content: HashMap<ControlId, ControlContent>,
    sequence: SequenceTracker,
}

impl Screen {
    pub(super) fn snapshot(&mut self, pad: &SurfaceDecl, diff: RenderDiff) -> Result<()> {
        let seq = diff.seq;
        if self.content.is_empty() {
            ensure!(seq == 1, "expected first render.diff sequence 1, got {seq}");
        } else if let Some(last) = self.sequence.last_seq() {
            ensure!(
                seq == last + 1,
                "expected resync sequence {}, got {seq}",
                last + 1
            );
        }
        let fresh = changes(pad, diff)?;
        for key in &pad.controls {
            ensure!(
                fresh.contains_key(&key.id),
                "full render.diff missing control {}",
                key.id
            );
        }
        self.content = fresh;
        self.sequence.on_snapshot(seq);
        Ok(())
    }

    pub(super) fn delta(&mut self, pad: &SurfaceDecl, diff: RenderDiff) -> Result<()> {
        let verdict = self.sequence.on_delta(diff.seq);
        ensure!(
            verdict == DeltaVerdict::Apply,
            "render.diff sequence: {verdict:?}"
        );
        self.content.extend(changes(pad, diff)?);
        Ok(())
    }
}

fn changes(pad: &SurfaceDecl, diff: RenderDiff) -> Result<HashMap<ControlId, ControlContent>> {
    ensure!(diff.surface == pad.id, "render.diff for the wrong surface");
    ensure!(
        (1..=1 << 53).contains(&diff.seq),
        "invalid render.diff sequence"
    );
    let mut result = HashMap::new();
    for item in diff.controls {
        let id = item.control;
        if !pad.controls.iter().any(|key| key.id == id) {
            continue;
        }
        ensure!(
            matches!(
                (pad.display, &item.content),
                (_, ControlContent::Clear)
                    | (DisplayTier::Led, ControlContent::Led { .. })
                    | (DisplayTier::RgbLed, ControlContent::RgbLed { .. })
                    | (DisplayTier::Bitmap { .. }, ControlContent::Bitmap { .. })
                    | (DisplayTier::Rich, ControlContent::Rich(_))
            ),
            "render.diff for {id} incompatible with {:?}",
            pad.display
        );
        ensure!(
            !result.contains_key(&id),
            "duplicate render.diff control {id}"
        );
        result.insert(id, item.content);
    }
    Ok(result)
}
