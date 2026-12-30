//! Data-only template manifests and structural input references.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use crate::id::{ConnectorId, ID_MAX_LEN};

mod input;
mod substitution;
pub use input::TemplateInput;
pub use substitution::substitute;

const SEGMENT: &str = "^[a-z0-9][a-z0-9_-]*$";
const MAX_ENTRIES: usize = 256;
const MAX_VERSION: usize = 256;

/// `template.yaml`. Declare requirements by connector ID and inputs by placeholder name.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct TemplateManifest {
    #[schemars(extend("pattern" = SEGMENT, "maxLength" = ID_MAX_LEN))]
    pub name: String,
    #[schemars(length(min = 1, max = MAX_VERSION))]
    pub version: String,
    #[serde(default)]
    #[schemars(extend("maxProperties" = MAX_ENTRIES, "propertyNames" = segment_schema()))]
    pub connectors: BTreeMap<String, String>,
    #[serde(default)]
    #[schemars(extend("maxProperties" = MAX_ENTRIES, "propertyNames" = segment_schema()))]
    pub inputs: BTreeMap<String, TemplateInput>,
}

fn segment_schema() -> Value {
    json!({"pattern": SEGMENT, "maxLength": ID_MAX_LEN})
}

fn segment(name: &str) -> bool {
    name.len() <= ID_MAX_LEN && !name.contains('.') && ConnectorId::new(name).is_ok()
}

impl std::fmt::Debug for TemplateManifest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TemplateManifest")
            .field("connectors", &self.connectors.len())
            .field("inputs", &self.inputs.len())
            .finish_non_exhaustive()
    }
}

/// Only validated identifiers and static diagnostics cross the error boundary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("template {0} must be a single model ID segment")]
    InvalidName(&'static str),
    #[error("expected a semantic template version")]
    InvalidVersion,
    #[error("invalid version requirement for connector {0}")]
    InvalidRequirement(String),
    #[error("missing required connector {0}")]
    MissingConnector(String),
    #[error("invalid installed version for connector {0}")]
    InvalidConnectorVersion(String),
    #[error("installed connector {0} does not meet the version requirement")]
    IncompatibleConnector(String),
    #[error("missing required template input {0}")]
    MissingInput(String),
    #[error("unknown template input {0}")]
    UnknownInput(String),
    #[error("invalid declaration for template input {0}: {1}")]
    InvalidDeclaration(String, &'static str),
    #[error("invalid value for template input {0}: {1}")]
    InvalidInput(String, &'static str),
    #[error("expected an input reference with a single model ID segment")]
    InvalidReference,
    #[error("template inputs cannot supply secret references")]
    SecretReference,
    #[error("template exceeds the {0} limit")]
    Limit(&'static str),
}

fn version(text: &str) -> Option<Version> {
    if text.len() > MAX_VERSION {
        return None;
    }
    Version::parse(text).ok()
}

impl TemplateManifest {
    /// Validate declarations, including defaults, without requiring an installation.
    pub fn validate(&self) -> Result<(), TemplateError> {
        self.check(None)
    }

    fn check(&self, versions: Option<&BTreeMap<String, String>>) -> Result<(), TemplateError> {
        if !segment(&self.name) {
            return Err(TemplateError::InvalidName("name"));
        }
        version(&self.version).ok_or(TemplateError::InvalidVersion)?;
        if self.connectors.len() > MAX_ENTRIES || self.inputs.len() > MAX_ENTRIES {
            return Err(TemplateError::Limit("manifest entry count"));
        }
        for (id, req) in &self.connectors {
            if !segment(id) {
                return Err(TemplateError::InvalidName("connector ID"));
            }
            if req.len() > MAX_VERSION {
                return Err(TemplateError::InvalidRequirement(id.clone()));
            }
            let req = VersionReq::parse(req)
                .map_err(|_| TemplateError::InvalidRequirement(id.clone()))?;
            if let Some(versions) = versions {
                let raw = versions
                    .get(id)
                    .ok_or_else(|| TemplateError::MissingConnector(id.clone()))?;
                let installed = version(raw)
                    .ok_or_else(|| TemplateError::InvalidConnectorVersion(id.clone()))?;
                if !req.matches(&installed) {
                    return Err(TemplateError::IncompatibleConnector(id.clone()));
                }
            }
        }
        for (name, spec) in &self.inputs {
            if !segment(name) {
                return Err(TemplateError::InvalidName("input name"));
            }
            spec.validate()
                .map_err(|why| TemplateError::InvalidDeclaration(name.clone(), why))?;
        }
        Ok(())
    }

    /// Check installed connector versions and return complete, typed, canonical values.
    pub fn resolve(
        &self,
        inputs: &BTreeMap<String, Value>,
        versions: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, Value>, TemplateError> {
        self.check(Some(versions))?;
        for name in inputs.keys() {
            if !segment(name) {
                return Err(TemplateError::InvalidName("input name"));
            }
            if !self.inputs.contains_key(name) {
                return Err(TemplateError::UnknownInput(name.clone()));
            }
        }
        let mut resolved = BTreeMap::new();
        for (name, spec) in &self.inputs {
            let value = match inputs.get(name) {
                Some(value) => spec
                    .checked(value)
                    .map_err(|why| TemplateError::InvalidInput(name.clone(), why))?,
                None => spec
                    .default_value()
                    .ok_or_else(|| TemplateError::MissingInput(name.clone()))?,
            };
            resolved.insert(name.clone(), value);
        }
        Ok(resolved)
    }
}

#[cfg(test)]
mod tests;
