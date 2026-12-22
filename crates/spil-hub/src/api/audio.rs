use serde::{Deserialize, Serialize};
use spil_model::id::ButtonId;
use spil_protocol::AssetHash;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AudioRoute {
    Monitor,
    Mic,
    Both,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioSettings {
    pub monitor: f64,
    pub mic: f64,
    pub duck: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            monitor: 1.0,
            mic: 1.0,
            duck: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SoundPad {
    pub id: ButtonId,
    pub label: String,
    pub sound: AssetHash,
    pub icon: Option<AssetHash>,
    pub route: AudioRoute,
    pub monitor: f64,
    pub mic: f64,
}

#[derive(Debug, Default, Serialize, TS)]
pub struct AudioBoard {
    pub machine: Option<String>,
    pub os: Option<String>,
    pub monitor: bool,
    pub mic: bool,
    pub settings: AudioSettings,
    pub pads: Vec<SoundPad>,
}

#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioRemove {
    pub id: ButtonId,
}

#[derive(Debug, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AudioTest {
    pub route: AudioRoute,
}

#[derive(Debug, Clone, Copy, Serialize, TS)]
pub struct AudioSegment {
    pub sequence: u64,
    pub sound: AssetHash,
}

pub(crate) fn export(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    AudioBoard::export_all(cfg)?;
    AudioSegment::export_all(cfg)?;
    AudioRemove::export_all(cfg)?;
    AudioTest::export_all(cfg)
}
