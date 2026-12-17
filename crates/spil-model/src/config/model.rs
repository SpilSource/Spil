use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::button::Button;
use crate::context::Context;
use crate::id::{ButtonId, ContextId, MachineGroupId, PageId, ProfileId};
use crate::machine::{AppAliases, MachineGroup};
use crate::page::Page;
use crate::profile::Profile;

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
    #[serde(default, skip_serializing_if = "AppAliases::is_empty")]
    #[ts(optional, as = "Option<AppAliases>")]
    pub app_aliases: AppAliases,
}
