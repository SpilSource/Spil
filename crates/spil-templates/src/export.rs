//! Export one effective profile as a self-contained set of template documents.

use std::{collections::BTreeMap, str::FromStr};

use serde_json::{Value, json};
use spil_model::{
    asset::AssetHash,
    button::ActionStep,
    config::Config,
    id::{InvalidId, ProfileId},
    profile::{MergeError, flatten},
};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("template name must be a single valid ID segment")]
    Name,
    #[error(transparent)]
    Profile(#[from] MergeError),
    #[error("invalid or overlong template ID: {0}")]
    Id(#[from] InvalidId),
    #[error("duplicate local ID after removing template namespace: {0}")]
    Collision(String),
    #[error("cannot export credentials or secret references")]
    Credential,
    #[error("use a SHA-256 asset hash instead of a path, URL or invalid asset")]
    Asset,
    #[error("reserved input reference in concrete button data")]
    Input,
    #[error(transparent)]
    Config(#[from] spil_config_files::Error),
    #[error("could not encode template YAML")]
    Encode,
}

/// Return relative paths and YAML text. No files are read or written.
pub fn export(
    config: &Config,
    profile: &ProfileId,
    name: &str,
) -> Result<BTreeMap<String, String>, ExportError> {
    if name.contains('.') || ProfileId::new(name).is_err() {
        return Err(ExportError::Name);
    }
    let selected = project(config, profile, name)?;
    let mut files = spil_config_files::canonical(&selected)?
        .into_iter()
        .map(|(path, bytes)| {
            let text = String::from_utf8(bytes).map_err(|_| ExportError::Encode)?;
            Ok((path, text))
        })
        .collect::<Result<BTreeMap<_, _>, ExportError>>()?;
    let mut inputs = Inputs::default();
    for button in selected.buttons.values() {
        // Start with the typed model so YAML scalar inference cannot change defaults.
        let mut doc = serde_json::to_value(button).map_err(|_| ExportError::Encode)?;
        let before = inputs.references;
        inputs.visit(&mut doc, "", Scope::Button)?;
        if inputs.references != before {
            let path = format!("buttons/{}.yaml", button.id);
            let text = files.get_mut(&path).ok_or(ExportError::Encode)?;
            let header = text.lines().next().unwrap_or_default();
            *text = format!("{header}\n{}", yaml(&doc)?);
        }
    }
    files.insert(
        "template.yaml".into(),
        yaml(&json!({
            "name": name, "version": "1.0.0", "connectors": {}, "inputs": inputs.definitions
        }))?,
    );
    Ok(files)
}

fn yaml(doc: &Value) -> Result<String, ExportError> {
    let mut text = serde_saphyr::to_string(doc).map_err(|_| ExportError::Encode)?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

// Only rewrite model IDs, never connector names, state paths or arbitrary text.
fn local<T: AsRef<str> + FromStr<Err = InvalidId>>(
    id: &mut T,
    name: &str,
) -> Result<(), ExportError> {
    let mut raw = id.as_ref();
    while let Some((_, rest)) = raw.strip_prefix("tpl.").and_then(|s| s.split_once('.')) {
        raw = rest;
    }
    // Check that installing the output can add its new namespace.
    ProfileId::new(format!("tpl.{name}.{raw}"))?;
    *id = raw.parse()?;
    Ok(())
}

fn project(config: &Config, id: &ProfileId, name: &str) -> Result<Config, ExportError> {
    let mut view = flatten(config, id)?;
    let mut profile = view
        .profiles
        .remove(id)
        .ok_or_else(|| MergeError::UnknownProfile(id.clone()))?;
    local(&mut profile.id, name)?;
    local(&mut profile.home, name)?;
    for page in profile.pages.iter_mut().chain(&mut profile.dock) {
        local(page, name)?;
    }
    let mut selected = Config::default();
    selected.profiles.insert(profile.id.clone(), profile);
    for mut page in view.pages.into_values() {
        local(&mut page.id, name)?;
        for placement in &mut page.placements {
            local(&mut placement.button, name)?;
        }
        if let Some(old) = selected.pages.insert(page.id.clone(), page) {
            return Err(ExportError::Collision(format!("pages/{}", old.id)));
        }
    }
    for mut button in view.buttons.into_values() {
        local(&mut button.id, name)?;
        let variants = button.variants.iter_mut().flat_map(|v| &mut v.actions);
        for step in button.actions.iter_mut().chain(variants) {
            if let ActionStep::Navigate { navigate } = step {
                local(navigate, name)?;
            }
        }
        if let Some(old) = selected.buttons.insert(button.id.clone(), button) {
            return Err(ExportError::Collision(format!("buttons/{}", old.id)));
        }
    }
    Ok(selected)
}

#[derive(Default)]
struct Inputs {
    definitions: BTreeMap<String, Value>,
    shared: BTreeMap<(&'static str, String), String>,
    references: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Button,
    Params,
    Literal,
}

impl Inputs {
    fn replace(&mut self, value: &mut Value, kind: &'static str, key: &str) {
        self.references += 1;
        // State paths and CAS hashes are identities. Equal parameter literals
        // (e.g. two volume levels) should remain independently configurable.
        let identity = matches!(kind, "state" | "asset").then(|| {
            (
                kind,
                value
                    .as_str()
                    .or_else(|| value["asset"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
            )
        });
        if let Some(id) = identity.as_ref().and_then(|key| self.shared.get(key)) {
            *value = json!({"input": id});
            return;
        }
        let stem = if identity.is_some() { kind } else { key };
        let stem: String = stem
            .chars()
            .take(32)
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        let id = format!("input_{}_{}", stem, self.definitions.len() + 1);
        if let Some(identity) = identity {
            self.shared.insert(identity, id.clone());
        }
        self.definitions
            .insert(id.clone(), json!({"type":kind, "default":value}));
        *value = json!({"input":id});
    }

    fn visit(&mut self, value: &mut Value, key: &str, scope: Scope) -> Result<(), ExportError> {
        if sensitive(key) {
            return Err(ExportError::Credential);
        }
        if key == "input" {
            return Err(ExportError::Input);
        }
        if matches!(key, "url" | "path") {
            return Err(ExportError::Asset);
        }
        let params = scope == Scope::Params;
        if scope != Scope::Literal && value.get("asset").is_some() {
            if value.as_object().is_none_or(|fields| fields.len() != 1) {
                return Err(ExportError::Asset);
            }
            value["asset"]
                .as_str()
                .and_then(|s| s.parse::<AssetHash>().ok())
                .ok_or(ExportError::Asset)?;
            self.replace(value, "asset", key);
            return Ok(());
        }
        if params && value.as_str().is_some_and(|s| s.starts_with("sha256:")) {
            value
                .as_str()
                .and_then(|s| s.parse::<AssetHash>().ok())
                .ok_or(ExportError::Asset)?;
            *value = json!({"asset":value});
            self.replace(value, "asset", key);
            return Ok(());
        }
        match value {
            Value::Object(map) => {
                for (field, child) in map {
                    // Comparison operands may contain arbitrary JSON, including
                    // objects with keys like "state" or "params".
                    let nested = match (scope, field.as_str()) {
                        (Scope::Button, "params") => Scope::Params,
                        (Scope::Button, "eq" | "ne" | "in") => Scope::Literal,
                        _ => scope,
                    };
                    self.visit(child, field, nested)?;
                }
            }
            Value::Array(list) => {
                for item in list {
                    self.visit(item, key, scope)?;
                }
            }
            Value::String(_) if scope == Scope::Button && key == "state" => {
                self.replace(value, "state", key)
            }
            Value::String(s) if params => {
                let raw = s.trim().to_ascii_lowercase().replace('\\', "/");
                if raw.contains("://")
                    || raw.get(1..3) == Some(":/")
                    || ["assets/", "/", "../", "./", "~/"]
                        .iter()
                        .any(|prefix| raw.starts_with(prefix))
                {
                    return Err(ExportError::Asset);
                }
                if raw.starts_with("bearer ") || raw.starts_with("basic ") {
                    return Err(ExportError::Credential);
                }
                self.replace(value, "string", key);
            }
            Value::Number(_) if params => self.replace(value, "number", key),
            Value::Bool(_) if params => self.replace(value, "bool", key),
            _ => {}
        }
        Ok(())
    }
}

fn sensitive(key: &str) -> bool {
    let key = key.to_ascii_lowercase().replace(['_', '-'], "");
    [
        "secret",
        "token",
        "authorization",
        "password",
        "passwd",
        "apikey",
        "cookie",
        "privatekey",
    ]
    .iter()
    .any(|suffix| key.ends_with(suffix))
}

#[cfg(test)]
mod tests;
