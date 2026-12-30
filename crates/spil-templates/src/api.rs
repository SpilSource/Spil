use crate::merge::TemplateEffect;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TemplateMode {
    Linked,
    Ejected,
    Eject,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateRequest {
    pub base: String,
    pub name: String,
    pub source: String,
    pub commit: String,
    pub inputs: BTreeMap<String, Value>,
    pub mode: TemplateMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TemplateApproval {
    pub request: TemplateRequest,
    pub token: String,
    pub approved: Vec<usize>,
}

#[derive(Debug, Serialize, TS)]
pub struct TemplateReview {
    pub plan: spil_config::ConfigPlan,
    pub effects: Vec<TemplateEffect>,
}

#[derive(Debug, Serialize, TS)]
pub struct TemplateInfo {
    pub name: String,
    pub commit: String,
    pub version: String,
    pub connectors: BTreeMap<String, String>,
    pub inputs: BTreeMap<String, InputField>,
}

#[derive(Debug, Serialize, TS)]
pub struct InputField {
    pub kind: String,
    pub choices: Vec<String>,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default: Option<Value>,
}

pub fn export_typescript(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    TemplateInfo::export_all(cfg)?;
    TemplateApproval::export_all(cfg)?;
    TemplateReview::export_all(cfg)
}
