use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;
use spil_platform::KeyChord;
use spil_protocol::AssetHash;

pub(super) const REVIEW_LENGTH: usize = 48;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Empty {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Play {
    pub sound: Sound,
    #[serde(default)]
    pub route: Route,
    #[serde(default = "unity")]
    #[schemars(range(min = 0, max = 1))]
    pub monitor: f64,
    #[serde(default = "unity")]
    #[schemars(range(min = 0, max = 1))]
    pub mic: f64,
    #[serde(default)]
    pub duck: bool,
}

fn unity() -> f64 {
    1.0
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Sound {
    pub asset: AssetHash,
}

#[derive(Default, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum Route {
    #[default]
    Both,
    Monitor,
    Mic,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Level {
    #[schemars(range(min = 0, max = 1))]
    pub level: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Mute {
    pub muted: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct AppLevel {
    #[schemars(length(min = 1, max = 128))]
    pub app: String,
    #[schemars(range(min = 0, max = 1))]
    pub level: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct AppMute {
    #[schemars(length(min = 1, max = 128))]
    pub app: String,
    pub muted: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Script {
    #[schemars(length(min = 1, max = REVIEW_LENGTH), regex(pattern = "^[ -~]+$"))]
    pub command: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Text {
    #[schemars(length(min = 1, max = REVIEW_LENGTH), regex(pattern = "^[ -~]+$"))]
    pub text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Chord {
    #[schemars(schema_with = "chord_schema")]
    pub chord: KeyChord,
}

fn chord_schema(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type":"object", "required":["modifiers","key"], "additionalProperties":false,
        "properties":{
            "modifiers":{"type":"array","uniqueItems":true,"maxItems":4,
                "items":{"type":"string","enum":["ctrl","alt","shift","meta"]}},
            "key":{"type":"object","minProperties":1,"maxProperties":1,"additionalProperties":false,
                "properties":{
                    "char":{"type":"string","minLength":1,"maxLength":1,"pattern":"^[ -~]$"},
                    "named":{"oneOf":[
                        {"type":"string","enum":["enter","escape","tab","space","backspace","delete",
                            "insert","home","end","page_up","page_down","up","down","left","right"]},
                        {"type":"object","required":["function"],"additionalProperties":false,
                            "properties":{"function":{"type":"integer","minimum":1,"maximum":24}}}
                    ]}
                }
            }
        }
    })
}
