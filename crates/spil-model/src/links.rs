//! Authored template subscriptions and the exact installed upstream baseline.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::{
    button::Button,
    config::Config,
    context::Context,
    id::{ButtonId, ContextId, PageId, ProfileId},
    page::Page,
    profile::Profile,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct TemplateLink {
    pub source: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct TemplateLock {
    #[schemars(regex(pattern = r"^[a-f0-9]{40}$"))]
    pub commit: String,
    pub upstream: Upstream,
}

/// Store only data a template can own. A lock cannot recursively embed links,
/// hub settings, local machines or connector definitions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(default, deny_unknown_fields)]
pub struct Upstream {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<ButtonId,Button>>")]
    pub buttons: BTreeMap<ButtonId, Button>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<ProfileId,Profile>>")]
    pub profiles: BTreeMap<ProfileId, Profile>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<PageId,Page>>")]
    pub pages: BTreeMap<PageId, Page>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<ContextId,Context>>")]
    pub contexts: BTreeMap<ContextId, Context>,
}

impl From<Config> for Upstream {
    fn from(config: Config) -> Self {
        Self {
            buttons: config.buttons,
            pages: config.pages,
            profiles: config.profiles,
            contexts: config.contexts,
        }
    }
}

impl From<Upstream> for Config {
    fn from(value: Upstream) -> Self {
        Self {
            buttons: value.buttons,
            pages: value.pages,
            profiles: value.profiles,
            contexts: value.contexts,
            ..Default::default()
        }
    }
}

impl TemplateLock {
    pub(crate) fn matches(&self, name: &str) -> bool {
        let prefix = format!("tpl.{name}.");
        let upstream = &self.upstream;
        self.commit.len() == 40
            && self
                .commit
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
            && upstream
                .buttons
                .keys()
                .map(ButtonId::as_str)
                .chain(upstream.pages.keys().map(PageId::as_str))
                .chain(upstream.profiles.keys().map(ProfileId::as_str))
                .chain(upstream.contexts.keys().map(ContextId::as_str))
                .all(|id| id.starts_with(&prefix))
            && Config::from(upstream.clone()).validate().is_ok()
    }
}
