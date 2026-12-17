use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Content type of a stored asset. Always sniffed from the bytes, never taken from a header.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(rename_all = "snake_case")]
pub enum MediaType {
    Png,
    Jpeg,
    Webp,
    Gif,
    Svg,
    Wav,
    Ogg,
    Mp3,
    Flac,
}

/// What a consumer wants an asset to be.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Icon,
    Sound,
    Image,
}

impl AssetKind {
    /// SVG is accepted for visual kinds because the hub rasterizes it before serving.
    pub fn accepts(self, media: MediaType) -> bool {
        use MediaType::*;
        match self {
            Self::Icon | Self::Image => matches!(media, Png | Jpeg | Webp | Gif | Svg),
            Self::Sound => matches!(media, Wav | Ogg | Mp3 | Flac),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn media_types_serialize_snake_case() {
        assert_eq!(serde_json::to_value(MediaType::Png).unwrap(), json!("png"));
        assert_eq!(
            serde_json::to_value(MediaType::Flac).unwrap(),
            json!("flac")
        );
        assert_eq!(
            serde_json::from_value::<MediaType>(json!("mp3")).unwrap(),
            MediaType::Mp3
        );
    }

    #[test]
    fn kinds_accept_matching_media() {
        for m in [
            MediaType::Png,
            MediaType::Jpeg,
            MediaType::Webp,
            MediaType::Gif,
            MediaType::Svg,
        ] {
            assert!(AssetKind::Icon.accepts(m), "{m:?}");
            assert!(AssetKind::Image.accepts(m), "{m:?}");
            assert!(!AssetKind::Sound.accepts(m), "{m:?}");
        }
        for m in [
            MediaType::Wav,
            MediaType::Ogg,
            MediaType::Mp3,
            MediaType::Flac,
        ] {
            assert!(AssetKind::Sound.accepts(m), "{m:?}");
            assert!(!AssetKind::Icon.accepts(m), "{m:?}");
            assert!(!AssetKind::Image.accepts(m), "{m:?}");
        }
    }

    #[test]
    fn kinds_serialize_snake_case() {
        assert_eq!(
            serde_json::to_value(AssetKind::Sound).unwrap(),
            json!("sound")
        );
    }
}
