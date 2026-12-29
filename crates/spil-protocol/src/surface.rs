//! Surface declarations: the controls a surface has and how it can display content.

use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ids::{ControlId, SurfaceId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    Button,
    Encoder,
    Fader,
    Touch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
}

fn one() -> u16 {
    1
}

/// Top-left cell and span of a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct GridPos {
    pub col: u16,
    pub row: u16,
    #[serde(default = "one")]
    pub w: u16,
    #[serde(default = "one")]
    pub h: u16,
}

impl GridPos {
    pub const fn cell(col: u16, row: u16) -> Self {
        Self {
            col,
            row,
            w: 1,
            h: 1,
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        let (ax, ay) = (u32::from(self.col), u32::from(self.row));
        let (bx, by) = (u32::from(other.col), u32::from(other.row));
        ax < bx + u32::from(other.w)
            && bx < ax + u32::from(self.w)
            && ay < by + u32::from(other.h)
            && by < ay + u32::from(self.h)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ControlDecl {
    pub id: ControlId,
    pub kind: ControlKind,
    pub at: GridPos,
}

/// How a surface can show per-control content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DisplayTier {
    None,
    Led,
    RgbLed,
    Bitmap { w: u16, h: u16 },
    Rich,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct SurfaceDecl {
    pub id: SurfaceId,
    pub kind: String,
    pub grid: GridSize,
    pub controls: Vec<ControlDecl>,
    pub display: DisplayTier,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SurfaceError {
    #[error("grid must have at least one column and one row")]
    EmptyGrid,
    #[error("bitmap display must have non-zero width and height")]
    EmptyBitmap,
    #[error("bitmap display exceeds 256 pixels per dimension")]
    OversizedBitmap,
    #[error("invalid surface id, kind or control id")]
    InvalidName,
    #[error("expected 1 to 512 controls")]
    ControlCount,
    #[error("duplicate control id {0}")]
    DuplicateControl(ControlId),
    #[error("control {0} has a zero-sized span")]
    EmptySpan(ControlId),
    #[error("control {0} extends outside the grid")]
    OutOfGrid(ControlId),
    #[error("controls {0} and {1} overlap")]
    Overlap(ControlId, ControlId),
}

impl SurfaceDecl {
    pub fn validate(&self) -> Result<(), SurfaceError> {
        if self.grid.cols == 0 || self.grid.rows == 0 {
            return Err(SurfaceError::EmptyGrid);
        }
        if matches!(
            self.display,
            DisplayTier::Bitmap { w: 0, .. } | DisplayTier::Bitmap { h: 0, .. }
        ) {
            return Err(SurfaceError::EmptyBitmap);
        }
        if matches!(self.display,DisplayTier::Bitmap{w,h} if w>256 || h>256) {
            return Err(SurfaceError::OversizedBitmap);
        }
        if !(1..=512).contains(&self.controls.len()) {
            return Err(SurfaceError::ControlCount);
        }
        let valid = |id: &str| {
            (1..=128).contains(&id.len()) && id == id.trim() && !id.contains(char::is_control)
        };
        if !valid(self.id.as_str())
            || !valid(&self.kind)
            || self.controls.iter().any(|c| !valid(c.id.as_str()))
        {
            return Err(SurfaceError::InvalidName);
        }
        let mut seen = HashSet::new();
        for control in &self.controls {
            if !seen.insert(&control.id) {
                return Err(SurfaceError::DuplicateControl(control.id.clone()));
            }
            if control.at.w == 0 || control.at.h == 0 {
                return Err(SurfaceError::EmptySpan(control.id.clone()));
            }
            let right = u32::from(control.at.col) + u32::from(control.at.w);
            let bottom = u32::from(control.at.row) + u32::from(control.at.h);
            if right > u32::from(self.grid.cols) || bottom > u32::from(self.grid.rows) {
                return Err(SurfaceError::OutOfGrid(control.id.clone()));
            }
        }
        for (i, a) in self.controls.iter().enumerate() {
            if let Some(b) = self.controls[i + 1..].iter().find(|b| a.at.overlaps(&b.at)) {
                return Err(SurfaceError::Overlap(a.id.clone(), b.id.clone()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn control(id: &str, at: GridPos) -> ControlDecl {
        ControlDecl {
            id: id.into(),
            kind: ControlKind::Button,
            at,
        }
    }

    fn surface(cols: u16, rows: u16, controls: Vec<ControlDecl>) -> SurfaceDecl {
        SurfaceDecl {
            id: "deck".into(),
            kind: "web".into(),
            grid: GridSize { cols, rows },
            controls,
            display: DisplayTier::Rich,
        }
    }

    #[test]
    fn oversized_display_and_ambiguous_names_fail_before_transport() {
        let mut pad = surface(1, 1, vec![control("a", GridPos::cell(0, 0))]);
        pad.display = DisplayTier::Bitmap { w: 257, h: 32 };
        assert!(pad.validate().is_err());
        pad.display = DisplayTier::Rich;
        pad.controls[0].id = "a ".into();
        assert!(pad.validate().is_err());
        pad.controls[0].id = "a".into();
        pad.kind = "pad\nv2".into();
        assert!(pad.validate().is_err());
    }

    #[test]
    fn valid_surface_passes() {
        let s = surface(
            3,
            2,
            vec![
                control("a", GridPos::cell(0, 0)),
                control(
                    "b",
                    GridPos {
                        col: 1,
                        row: 0,
                        w: 2,
                        h: 2,
                    },
                ),
            ],
        );
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn zero_sized_grid_and_bitmap_are_rejected() {
        assert_eq!(
            surface(0, 2, vec![]).validate(),
            Err(SurfaceError::EmptyGrid)
        );
        assert_eq!(
            surface(2, 0, vec![]).validate(),
            Err(SurfaceError::EmptyGrid)
        );
        let mut s = surface(1, 1, vec![]);
        s.display = DisplayTier::Bitmap { w: 72, h: 0 };
        assert_eq!(s.validate(), Err(SurfaceError::EmptyBitmap));
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let s = surface(
            2,
            1,
            vec![
                control("a", GridPos::cell(0, 0)),
                control("a", GridPos::cell(1, 0)),
            ],
        );
        assert_eq!(
            s.validate(),
            Err(SurfaceError::DuplicateControl("a".into()))
        );
    }

    #[test]
    fn controls_must_fit_inside_the_grid() {
        let s = surface(2, 2, vec![control("a", GridPos::cell(2, 0))]);
        assert_eq!(s.validate(), Err(SurfaceError::OutOfGrid("a".into())));
        let wide = surface(
            2,
            2,
            vec![control(
                "w",
                GridPos {
                    col: 1,
                    row: 0,
                    w: 2,
                    h: 1,
                },
            )],
        );
        assert_eq!(wide.validate(), Err(SurfaceError::OutOfGrid("w".into())));
    }

    #[test]
    fn span_extent_cannot_overflow_into_a_false_fit() {
        let s = surface(
            2,
            2,
            vec![control(
                "a",
                GridPos {
                    col: u16::MAX,
                    row: 0,
                    w: 2,
                    h: 1,
                },
            )],
        );
        assert_eq!(s.validate(), Err(SurfaceError::OutOfGrid("a".into())));
    }

    #[test]
    fn zero_span_is_rejected() {
        let s = surface(
            2,
            2,
            vec![control(
                "a",
                GridPos {
                    col: 0,
                    row: 0,
                    w: 0,
                    h: 1,
                },
            )],
        );
        assert_eq!(s.validate(), Err(SurfaceError::EmptySpan("a".into())));
    }

    #[test]
    fn overlapping_spans_are_rejected_but_adjacent_ones_are_not() {
        let overlap = surface(
            3,
            1,
            vec![
                control(
                    "a",
                    GridPos {
                        col: 0,
                        row: 0,
                        w: 2,
                        h: 1,
                    },
                ),
                control("b", GridPos::cell(1, 0)),
            ],
        );
        assert_eq!(
            overlap.validate(),
            Err(SurfaceError::Overlap("a".into(), "b".into()))
        );
        let adjacent = surface(
            3,
            1,
            vec![
                control(
                    "a",
                    GridPos {
                        col: 0,
                        row: 0,
                        w: 2,
                        h: 1,
                    },
                ),
                control("b", GridPos::cell(2, 0)),
            ],
        );
        assert_eq!(adjacent.validate(), Ok(()));
    }

    #[test]
    fn adjacency_holds_regardless_of_declaration_order_and_axis() {
        let wide = GridPos {
            col: 0,
            row: 0,
            w: 2,
            h: 2,
        };
        let right_first = surface(
            3,
            3,
            vec![control("b", GridPos::cell(2, 0)), control("a", wide)],
        );
        assert_eq!(right_first.validate(), Ok(()));
        let below_first = surface(
            3,
            3,
            vec![control("b", GridPos::cell(0, 2)), control("a", wide)],
        );
        assert_eq!(below_first.validate(), Ok(()));
    }

    #[test]
    fn grid_pos_span_defaults_to_one() {
        let c: ControlDecl =
            serde_json::from_value(json!({"id": "a", "kind": "fader", "at": {"col": 1, "row": 2}}))
                .unwrap();
        assert_eq!(c.at, GridPos::cell(1, 2));
    }

    #[test]
    fn display_tier_wire_shapes() {
        assert_eq!(
            serde_json::to_value(DisplayTier::RgbLed).unwrap(),
            json!({"type": "rgb_led"})
        );
        assert_eq!(
            serde_json::to_value(DisplayTier::Bitmap { w: 72, h: 72 }).unwrap(),
            json!({"type": "bitmap", "w": 72, "h": 72})
        );
        assert_eq!(
            serde_json::from_value::<DisplayTier>(json!({"type": "none"})).unwrap(),
            DisplayTier::None
        );
    }
}
