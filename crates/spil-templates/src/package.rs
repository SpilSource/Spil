use std::collections::BTreeMap;

use crate::{Error, InputField, Source, TemplateInfo, TemplateRequest};
use serde::de::DeserializeOwned;
use serde_json::Value;
use spil_model::{
    config::Config,
    template::{TemplateManifest, substitute},
};

fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T, Error> {
    if data.len() > 1024 * 1024 {
        return Err(Error::Package);
    }
    let options = serde_saphyr::options! {
        budget:serde_saphyr::budget!{max_documents:1,max_aliases:0,max_inclusion_depth:0},
        with_snippet:false,
    };
    serde_saphyr::from_slice_with_options(data, options).map_err(|_| Error::Package)
}

fn manifest(source: &Source) -> Result<TemplateManifest, Error> {
    let manifest: TemplateManifest =
        decode(source.files.get("template.yaml").ok_or(Error::Package)?)?;
    manifest.validate()?;
    Ok(manifest)
}

pub(super) fn describe(source: &Source) -> Result<TemplateInfo, Error> {
    let manifest = manifest(source)?;
    let mut inputs = BTreeMap::new();
    for (key, field) in &manifest.inputs {
        let value = serde_json::to_value(field)?;
        inputs.insert(
            key.clone(),
            InputField {
                kind: value["type"].as_str().ok_or(Error::Package)?.to_owned(),
                description: match field {
                    spil_model::template::TemplateInput::Number { min, max, .. } => {
                        [("Minimum", min), ("Maximum", max)]
                            .into_iter()
                            .filter_map(|(label, n)| n.as_ref().map(|n| format!("{label}: {n}")))
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                    spil_model::template::TemplateInput::Entity {
                        domain: Some(domain),
                        ..
                    } => format!("Domain: {domain}"),
                    _ => String::new(),
                },
                choices: value
                    .get("choices")
                    .or_else(|| value.get("values"))
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                default: value.get("default").cloned(),
            },
        );
    }
    Ok(TemplateInfo {
        name: manifest.name,
        version: manifest.version,
        commit: source.commit.clone(),
        connectors: manifest.connectors,
        inputs,
    })
}

pub(super) fn materialize(
    current: &Config,
    request: &TemplateRequest,
    source: Source,
) -> Result<Config, Error> {
    if request.commit != source.commit {
        return Err(Error::Changed);
    }
    let manifest = manifest(&source)?;
    if manifest.name != request.name {
        return Err(Error::Identity);
    }
    let versions = ["mock", "pc", "obs"]
        .into_iter()
        .chain(current.connectors.keys().map(|id| id.as_str()))
        .chain(current.machines.keys().map(|id| id.as_str()))
        .map(|name| (name.to_owned(), env!("CARGO_PKG_VERSION").to_owned()))
        .collect();
    let resolved = manifest.resolve(&request.inputs, &versions)?;
    let mut files = spil_config_files::Files::new();
    let mut budget = 16 * 1024 * 1024usize;
    for (path, data) in source.files {
        if path == "template.yaml" {
            continue;
        }
        if !(path == "contexts.yaml"
            || ["buttons/", "pages/", "profiles/"]
                .iter()
                .any(|dir| path.starts_with(dir)))
            || !path.ends_with(".yaml")
        {
            return Err(Error::Package);
        }
        let mut value: Value = decode(&data)?;
        substitute(&mut value, &resolved)?;
        let bytes = serde_json::to_vec(&value)?;
        budget = budget.checked_sub(bytes.len()).ok_or(Error::Package)?;
        // The normal parser owns file budgets, duplicate IDs and reference
        // validation. Re-encode interpolated values, never splice YAML text.
        files.insert(path, bytes);
    }
    let parsed = spil_config_files::parse(&files)?;
    if parsed.profiles.is_empty() {
        return Err(Error::Package);
    }
    Ok(spil_model::namespace::namespace(&parsed, &request.name)?)
}
