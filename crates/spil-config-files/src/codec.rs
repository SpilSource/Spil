use std::collections::BTreeMap;

use serde::{Serialize, de::DeserializeOwned};
use spil_model::{
    button::Button, config::Config, connector::Connector, context::Context, machine::MachineGroup,
    page::Page, profile::Profile,
};

use crate::{Budget, Error, Files, tree};

fn decode<T: DeserializeOwned>(path: &str, data: &[u8]) -> Result<T, Error> {
    if path.ends_with(".json") {
        return serde_json::from_slice(data).map_err(|source| Error::Json {
            path: path.into(),
            source,
        });
    }
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! { max_documents: 1, max_aliases: 0, max_inclusion_depth: 0 },
        with_snippet: false,
    };
    serde_saphyr::from_slice_with_options(data, options).map_err(|source| Error::Yaml {
        path: path.into(),
        source: Box::new(source),
    })
}

#[derive(Default)]
struct Sources(BTreeMap<String, String>);

impl Sources {
    fn record(&mut self, kind: &str, id: &str, source: String) -> Result<(), Error> {
        let location = format!("{kind}/{id}");
        if let Some(first) = self.0.get(&location) {
            return Err(Error::Duplicate {
                location,
                first: first.clone(),
                second: source,
            });
        }
        self.0.insert(location, source);
        Ok(())
    }

    fn validate(&self, config: &Config) -> Result<(), Error> {
        config.validate().map_err(|mut errors| {
            for error in &mut errors {
                if let Some(path) = self.0.get(&error.location) {
                    error.location = format!("{path}: {}", error.location);
                }
            }
            Error::Validation(errors)
        })
    }
}

/// Assemble by declared ID, then validate references across the complete snapshot.
pub fn parse(files: &Files) -> Result<Config, Error> {
    let mut budget = Budget::default();
    let mut config = Config::default();
    let mut sources = Sources::default();
    for (path, data) in files {
        budget.charge(path, data.len())?;
        match tree::kind(path)? {
            "buttons" => {
                let button: Button = decode(path, data)?;
                sources.record("buttons", button.id.as_str(), path.clone())?;
                config.buttons.insert(button.id.clone(), button);
            }
            "pages" => {
                let page: Page = decode(path, data)?;
                sources.record("pages", page.id.as_str(), path.clone())?;
                config.pages.insert(page.id.clone(), page);
            }
            "profiles" => {
                let profile: Profile = decode(path, data)?;
                sources.record("profiles", profile.id.as_str(), path.clone())?;
                config.profiles.insert(profile.id.clone(), profile);
            }
            "connectors" => {
                let connector: Connector = decode(path, data)?;
                sources.record("connectors", connector.id().as_str(), path.clone())?;
                config.connectors.insert(connector.id().clone(), connector);
            }
            "contexts.yaml" => {
                for (i, context) in decode::<Vec<Context>>(path, data)?.into_iter().enumerate() {
                    sources.record("contexts", context.id.as_str(), format!("{path}[{i}]"))?;
                    config.contexts.insert(context.id.clone(), context);
                }
            }
            "machines.yaml" => {
                for (i, group) in decode::<Vec<MachineGroup>>(path, data)?
                    .into_iter()
                    .enumerate()
                {
                    sources.record("machines", group.id.as_str(), format!("{path}[{i}]"))?;
                    config.machines.insert(group.id.clone(), group);
                }
            }
            "app-aliases.yaml" => config.app_aliases = decode(path, data)?,
            "surfaces.yaml" => config.surfaces = decode(path, data)?,
            "templates.yaml" => config.templates = decode(path, data)?,
            "spil.lock" => config.template_locks = decode(path, data)?,
            _ => return Err(crate::invalid(path, "unmanaged configuration path")),
        }
    }
    sources.validate(&config)?;
    Ok(config)
}

/// Generate deterministic, schema-linked YAML. Empty collections need no files.
pub fn canonical(config: &Config) -> Result<Files, Error> {
    config.validate().map_err(Error::Validation)?;
    let mut output = Output::default();
    for (id, button) in &config.buttons {
        output.add(format!("buttons/{id}.yaml"), "button", button)?;
    }
    for (id, page) in &config.pages {
        output.add(format!("pages/{id}.yaml"), "page", page)?;
    }
    for (id, profile) in &config.profiles {
        output.add(format!("profiles/{id}.yaml"), "profile", profile)?;
    }
    for (id, connector) in &config.connectors {
        output.add(format!("connectors/{id}.yaml"), "connector", connector)?;
    }
    if !config.contexts.is_empty() {
        output.add(
            "contexts.yaml".into(),
            "contexts",
            &config.contexts.values().collect::<Vec<_>>(),
        )?;
    }
    if !config.machines.is_empty() {
        output.add(
            "machines.yaml".into(),
            "machines",
            &config.machines.values().collect::<Vec<_>>(),
        )?;
    }
    if !config.surfaces.is_empty() {
        output.add("surfaces.yaml".into(), "surfaces", &config.surfaces)?;
    }
    if !config.templates.is_empty() {
        output.add("templates.yaml".into(), "templates", &config.templates)?;
        output.add("spil.lock".into(), "spil.lock", &config.template_locks)?;
    }
    if !config.app_aliases.is_empty() {
        output.add(
            "app-aliases.yaml".into(),
            "app-aliases",
            &config.app_aliases,
        )?;
    }
    // JSON and YAML have different nesting budgets and scalar inference.
    // Reject a lossy or unreadable snapshot before the caller can install it.
    let reloaded = parse(&output.files)?;
    if reloaded != *config {
        let changes = crate::diff(config, &reloaded);
        let path = changes.first().map_or("spil.d", |change| &change.path);
        return Err(crate::invalid(path, "value changed during YAML round trip"));
    }
    Ok(output.files)
}

#[derive(Default)]
struct Output {
    files: Files,
    budget: Budget,
}

impl Output {
    fn add(&mut self, path: String, schema: &str, value: &impl Serialize) -> Result<(), Error> {
        let parent = if path.contains('/') { "../.." } else { ".." };
        let mut yaml =
            format!("# yaml-language-server: $schema={parent}/schemas/{schema}.schema.json\n");
        serde_saphyr::to_fmt_writer(&mut yaml, value).map_err(|source| Error::Encode {
            path: path.clone(),
            source,
        })?;
        if !yaml.ends_with('\n') {
            yaml.push('\n');
        }
        self.budget.charge(&path, yaml.len())?;
        self.files.insert(path, yaml.into_bytes());
        Ok(())
    }
}
