use std::fmt;

use crate::id::ProfileId;
use crate::page::{Cell, GridSize};

/// What kind of object a reference points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Button,
    Page,
    Profile,
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Button => "button",
            Self::Page => "page",
            Self::Profile => "profile",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationKind {
    #[error(
        "templates.yaml requires matching names and namespaced, commit-pinned upstream snapshots in spil.lock"
    )]
    TemplateLock,
    #[error(transparent)]
    Surface(#[from] crate::surface::SurfaceLayoutError),
    #[error(transparent)]
    Connector(#[from] crate::connector::ConnectorError),
    #[error(transparent)]
    Profile(#[from] crate::profile::MergeError),
    #[error("id \"{id}\" does not match its key \"{key}\"")]
    IdMismatch { key: String, id: String },
    #[error("{field} references unknown {target} \"{id}\"")]
    UnknownReference {
        field: String,
        target: Target,
        id: String,
    },
    #[error("extends cycle {}", join_cycle(.0))]
    ExtendsCycle(Vec<ProfileId>),
    #[error("placement {index} at (col {}, row {}) is outside the {}x{} grid", .cell.col, .cell.row, .grid.cols, .grid.rows)]
    OutOfGrid {
        index: usize,
        cell: Cell,
        grid: GridSize,
    },
    #[error("placements {first} and {second} both use cell (col {}, row {})", .cell.col, .cell.row)]
    OverlappingCells {
        first: usize,
        second: usize,
        cell: Cell,
    },
}

fn join_cycle(ids: &[ProfileId]) -> String {
    ids.iter()
        .map(ProfileId::as_str)
        .collect::<Vec<_>>()
        .join(" -> ")
}

/// One problem found by [`super::Config::validate`], located by `<kind>/<key>`, e.g. `pages/main`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{location}: {kind}")]
pub struct ValidationError {
    pub location: String,
    pub kind: ValidationKind,
}
