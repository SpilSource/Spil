use serde::{Deserialize, Serialize};
use spil_model::asset::{AssetHash, AssetKind};
use ts_rs::TS;

#[derive(Serialize, TS)]
pub(super) struct AssetSources {
    pub approved_hosts: Vec<String>,
    pub entries: Vec<SourceEntry>,
    pub audit: Vec<String>,
}

#[derive(Serialize, TS)]
pub(super) struct SourceEntry {
    pub source: String,
    pub kind: AssetKind,
    pub hash: AssetHash,
    pub size: u64,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub(super) struct SourceApproval {
    pub host: String,
}

#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub(super) struct SourceRequest {
    pub source: String,
    pub kind: AssetKind,
    pub refresh: bool,
    pub expected: Option<AssetHash>,
}

#[derive(Serialize, TS)]
pub(super) struct SourcePlan {
    pub before: Option<AssetHash>,
    pub after: Option<AssetHash>,
    pub size: Option<u64>,
    pub host: Option<String>,
    pub message: String,
    pub blocked: bool,
}

pub(crate) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    AssetSources::export_all(cfg)?;
    SourceApproval::export_all(cfg)?;
    SourceRequest::export_all(cfg)?;
    SourcePlan::export_all(cfg)
}
