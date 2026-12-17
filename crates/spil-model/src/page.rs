use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::id::{ButtonId, PageId};

/// Zero-based grid position; `col` grows rightwards and `row` downwards.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub col: u16,
    pub row: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
}

impl GridSize {
    /// Columns and rows are counts, so the last valid index is one less.
    pub fn contains(&self, cell: Cell) -> bool {
        cell.col < self.cols && cell.row < self.rows
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub button: ButtonId,
    pub at: Cell,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub id: PageId,
    /// Free-form note; takes the place of YAML comments, which the UI does not preserve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    /// Without a grid, placements are not bounds-checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grid: Option<GridSize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<Placement>>")]
    pub placements: Vec<Placement>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(v: serde_json::Value) -> Page {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn parses_a_page_with_a_grid_and_placements() {
        let p = page(json!({
            "id": "main", "title": "Main", "grid": {"cols": 5, "rows": 3},
            "placements": [{"button": "mute", "at": {"col": 0, "row": 1}}]
        }));
        assert_eq!(p.grid, Some(GridSize { cols: 5, rows: 3 }));
        assert_eq!(p.placements[0].at, Cell { col: 0, row: 1 });
        assert_eq!(p.placements[0].button.as_str(), "mute");
    }

    #[test]
    fn minimal_page_serializes_to_its_id_only() {
        let p = page(json!({"id": "main"}));
        assert_eq!(serde_json::to_value(&p).unwrap(), json!({"id": "main"}));
    }

    #[test]
    fn rejects_unknown_fields_and_negative_cells() {
        assert!(serde_json::from_value::<Page>(json!({"id": "a", "oops": 1})).is_err());
        assert!(serde_json::from_value::<Cell>(json!({"col": -1, "row": 0})).is_err());
        assert!(serde_json::from_value::<Cell>(json!({"col": 0, "row": 0, "z": 0})).is_err());
        assert!(serde_json::from_value::<Placement>(json!({"button": "a"})).is_err());
    }

    #[test]
    fn grid_contains_is_exclusive_at_the_far_edge() {
        let g = GridSize { cols: 5, rows: 3 };
        assert!(g.contains(Cell { col: 0, row: 0 }));
        assert!(g.contains(Cell { col: 4, row: 2 }));
        assert!(!g.contains(Cell { col: 5, row: 2 }));
        assert!(!g.contains(Cell { col: 4, row: 3 }));
        assert!(!GridSize { cols: 0, rows: 0 }.contains(Cell { col: 0, row: 0 }));
    }

    #[test]
    fn schema_forbids_extra_fields() {
        let s = serde_json::to_value(schemars::schema_for!(Page)).unwrap();
        assert_eq!(s["additionalProperties"], json!(false));
        assert_eq!(s["required"], json!(["id"]));
    }
}
