//! Per-control render diffs sent from the hub to surfaces.
//!
//! `rich` surfaces receive the semantic model, `bitmap` surfaces a server-rendered PNG
//! referenced by asset hash, LED tiers a colour or on/off.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::asset::AssetHash;
use crate::ids::{ControlId, SurfaceId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct RenderDiff {
    pub surface: SurfaceId,
    /// Per-surface counter; must stay at or below 2^53.
    pub seq: u64,
    /// Only controls whose content changed.
    pub controls: Vec<ControlRender>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ControlRender {
    pub control: ControlId,
    pub content: ControlContent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlContent {
    Clear,
    Rich(RichButton),
    Bitmap { asset: AssetHash },
    Led { on: bool },
    RgbLed { rgb: [u8; 3] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Neutral,
    Accent,
    Positive,
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Idle,
    Pending,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct RichButton {
    /// Already resolved from state; surfaces do not interpolate.
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub icon: Option<String>,
    pub tone: Tone,
    pub active: bool,
    /// `false` when the backing source is unreachable.
    pub available: bool,
    pub activity: Activity,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn content_variants_wire_shapes() {
        let cases = [
            (ControlContent::Clear, json!({"type": "clear"})),
            (
                ControlContent::Led { on: true },
                json!({"type": "led", "on": true}),
            ),
            (
                ControlContent::RgbLed { rgb: [255, 0, 16] },
                json!({"type": "rgb_led", "rgb": [255, 0, 16]}),
            ),
            (
                ControlContent::Bitmap {
                    asset: AssetHash::from_digest([0xab; 32]),
                },
                json!({"type": "bitmap", "asset": format!("sha256:{}", "ab".repeat(32))}),
            ),
            (
                ControlContent::Rich(RichButton {
                    label: "Mute".into(),
                    icon: Some("mic-off".into()),
                    tone: Tone::Danger,
                    active: true,
                    available: true,
                    activity: Activity::Pending,
                }),
                json!({
                    "type": "rich",
                    "label": "Mute",
                    "icon": "mic-off",
                    "tone": "danger",
                    "active": true,
                    "available": true,
                    "activity": "pending"
                }),
            ),
        ];
        for (content, wire) in cases {
            assert_eq!(serde_json::to_value(&content).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<ControlContent>(wire).unwrap(),
                content
            );
        }
    }

    #[test]
    fn diff_carries_only_changed_controls() {
        let diff = RenderDiff {
            surface: "deck".into(),
            seq: 9,
            controls: vec![ControlRender {
                control: "b1".into(),
                content: ControlContent::Clear,
            }],
        };
        assert_eq!(
            serde_json::to_value(&diff).unwrap(),
            json!({"surface": "deck", "seq": 9, "controls": [{"control": "b1", "content": {"type": "clear"}}]})
        );
    }

    #[test]
    fn rich_button_without_icon_omits_it() {
        let btn = RichButton {
            label: "x".into(),
            icon: None,
            tone: Tone::Neutral,
            active: false,
            available: false,
            activity: Activity::Idle,
        };
        assert!(serde_json::to_value(&btn).unwrap().get("icon").is_none());
    }

    #[test]
    fn bitmap_with_a_malformed_asset_hash_is_rejected() {
        let wire = json!({"type": "bitmap", "asset": "sha256-ab"});
        assert!(serde_json::from_value::<ControlContent>(wire).is_err());
    }
}
