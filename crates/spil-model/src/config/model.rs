use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::button::{ActionStep, Button, Invoke};
use crate::connector::Connector;
use crate::context::Context;
use crate::id::{ButtonId, ConnectorId, ContextId, MachineGroupId, PageId, ProfileId};
use crate::links::{TemplateLink, TemplateLock};
use crate::machine::{AppAliases, MachineGroup};
use crate::page::Page;
use crate::profile::Profile;
use crate::surface::SurfaceLayouts;

/// Everything a Spil hub loads from its config directory, keyed by object id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<ButtonId, Button>>")]
    pub buttons: BTreeMap<ButtonId, Button>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<PageId, Page>>")]
    pub pages: BTreeMap<PageId, Page>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<ProfileId, Profile>>")]
    pub profiles: BTreeMap<ProfileId, Profile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<ContextId, Context>>")]
    pub contexts: BTreeMap<ContextId, Context>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<MachineGroupId, MachineGroup>>")]
    pub machines: BTreeMap<MachineGroupId, MachineGroup>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<ConnectorId, Connector>>")]
    pub connectors: BTreeMap<ConnectorId, Connector>,
    #[serde(default, skip_serializing_if = "AppAliases::is_empty")]
    #[ts(optional, as = "Option<AppAliases>")]
    pub app_aliases: AppAliases,
    #[serde(default, skip_serializing_if = "SurfaceLayouts::is_empty")]
    #[ts(optional, as = "Option<SurfaceLayouts>")]
    pub surfaces: SurfaceLayouts,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<String,TemplateLink>>")]
    pub templates: BTreeMap<String, TemplateLink>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, as = "Option<BTreeMap<String,TemplateLock>>")]
    pub template_locks: BTreeMap<String, TemplateLock>,
}

impl Config {
    /// State needed for rendering, variant selection and context switching.
    pub fn state_paths(&self) -> impl Iterator<Item = &spil_protocol::StatePath> {
        self.contexts
            .values()
            .flat_map(|c| c.when.state_paths())
            .chain(self.buttons.values().flat_map(|button| {
                button
                    .active_when
                    .iter()
                    .chain(&button.available_when)
                    .chain(button.variants.iter().map(|variant| &variant.when))
                    .flat_map(|condition| condition.state_paths())
                    .chain(button.label.iter().flat_map(|label| label.state_paths()))
            }))
            .chain(
                self.profiles
                    .values()
                    .flat_map(|p| p.overrides.state_paths()),
            )
    }

    /// Include replacement steps even when no current context selects the profile.
    pub fn invocations(&self) -> impl Iterator<Item = (&ButtonId, &Invoke)> {
        self.buttons
            .iter()
            .flat_map(|(id, button)| {
                button.all_steps().filter_map(move |step| match step {
                    ActionStep::Invoke(call) => Some((id, call)),
                    _ => None,
                })
            })
            .chain(
                self.profiles
                    .values()
                    .flat_map(|p| p.overrides.invocations()),
            )
    }
}
