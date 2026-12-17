use std::fmt;

use schemars::JsonSchema;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use ts_rs::TS;

use crate::asset::{AssetRef, AssetRefError};
use crate::id::GlyphName;

/// A button icon: an asset in any [`AssetRef`] form, or `{ glyph: <name> }` for a built-in.
///
/// A bare string is always an asset reference, so a glyph can never be mistaken for one:
/// glyphs exist only in the map form.
#[derive(Debug, Clone, PartialEq, JsonSchema, TS)]
#[schemars(with = "IconShape")]
#[ts(as = "IconShape")]
pub enum Icon {
    Asset(AssetRef),
    Glyph(GlyphName),
}

/// Mirror of the wire shape, used only to derive the JSON Schema and TypeScript types.
#[derive(JsonSchema, TS)]
#[serde(untagged, deny_unknown_fields)]
#[schemars(rename = "Icon")]
#[ts(rename = "Icon")]
#[allow(dead_code, unreachable_pub)]
pub(super) enum IconShape {
    Asset(AssetRef),
    Glyph { glyph: GlyphName },
}

struct IconVisitor;

impl<'de> Visitor<'de> for IconVisitor {
    type Value = Icon;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an icon: an asset reference or `{ glyph: <name> }`")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        AssetRef::from_sugar(v).map(Icon::Asset).map_err(E::custom)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        match map.next_key::<String>()? {
            None => Err(de::Error::custom(AssetRefError::NoSource)),
            Some(key) if key == "glyph" => {
                let glyph = map.next_value()?;
                if map.next_key::<String>()?.is_some() {
                    return Err(de::Error::custom(
                        "`glyph` cannot be combined with other keys",
                    ));
                }
                Ok(Icon::Glyph(glyph))
            }
            first => AssetRef::visit_map_after(first, map).map(Icon::Asset),
        }
    }
}

impl<'de> Deserialize<'de> for Icon {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(IconVisitor)
    }
}

#[derive(Serialize)]
struct GlyphOut<'a> {
    glyph: &'a GlyphName,
}

impl Serialize for Icon {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Asset(asset) => asset.serialize(serializer),
            Self::Glyph(glyph) => GlyphOut { glyph }.serialize(serializer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::AssetRef;
    use serde_json::{Value, json};

    const HEX: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn icon(v: Value) -> Icon {
        serde_json::from_value(v).unwrap()
    }

    fn err(v: Value) -> String {
        serde_json::from_value::<Icon>(v).unwrap_err().to_string()
    }

    #[test]
    fn parses_every_asset_form() {
        assert!(matches!(
            icon(json!({"asset": format!("sha256:{HEX}")})),
            Icon::Asset(AssetRef::Hash { .. })
        ));
        assert!(matches!(
            icon(json!({"url": "https://a.example/x.png"})),
            Icon::Asset(AssetRef::Url { .. })
        ));
        assert!(matches!(
            icon(json!({"path": "assets/x.png"})),
            Icon::Asset(AssetRef::Path { .. })
        ));
        assert!(matches!(
            icon(json!("assets/x.png")),
            Icon::Asset(AssetRef::Path { .. })
        ));
        assert!(matches!(
            icon(json!("https://a.example/x.png")),
            Icon::Asset(AssetRef::Url { .. })
        ));
        assert!(matches!(
            icon(json!(format!("sha256:{HEX}"))),
            Icon::Asset(AssetRef::Hash { .. })
        ));
        assert!(matches!(
            icon(json!({"url": "https://a.example/x.png", "sha256": format!("sha256:{HEX}")})),
            Icon::Asset(AssetRef::Url {
                sha256: Some(_),
                ..
            })
        ));
    }

    #[test]
    fn parses_glyphs_only_in_map_form() {
        let Icon::Glyph(g) = icon(json!({"glyph": "mic-off"})) else {
            panic!("not glyph")
        };
        assert_eq!(g.as_str(), "mic-off");
        let e = err(json!("mic-off"));
        assert!(
            e.contains("unrecognized asset reference \"mic-off\""),
            "{e}"
        );
    }

    #[test]
    fn serializes_assets_in_map_form_and_glyphs_as_maps() {
        assert_eq!(
            serde_json::to_value(icon(json!("assets/x.png"))).unwrap(),
            json!({"path": "assets/x.png"})
        );
        assert_eq!(
            serde_json::to_value(icon(json!({"glyph": "mic-off"}))).unwrap(),
            json!({"glyph": "mic-off"})
        );
    }

    #[test]
    fn glyph_cannot_be_mixed_with_asset_keys() {
        assert!(
            err(json!({"glyph": "a", "path": "assets/x.png"}))
                .contains("`glyph` cannot be combined with other keys")
        );
        let ordered = serde_json::from_str::<Icon>(r#"{"path": "assets/x.png", "glyph": "a"}"#)
            .unwrap_err()
            .to_string();
        assert!(ordered.contains("unknown field `glyph`"), "{ordered}");
    }

    #[test]
    fn glyph_names_are_validated() {
        assert!(err(json!({"glyph": "Mic Off"})).contains("invalid id"));
    }

    #[test]
    fn asset_errors_pass_through() {
        assert!(err(json!({})).contains("asset reference needs one of"));
        assert!(err(json!({"path": "x.png"})).contains("must start with `assets/`"));
        assert!(err(json!(5)).contains("invalid type"));
    }

    #[test]
    fn schema_and_typescript() {
        use ts_rs::TS;
        let schema = serde_json::to_value(schemars::schema_for!(Icon))
            .unwrap()
            .to_string();
        assert!(
            schema.contains("glyph") && schema.contains("AssetRef"),
            "{schema}"
        );
        let decl = Icon::decl(&ts_rs::Config::default());
        assert!(decl.starts_with("type Icon ="), "{decl}");
        assert!(
            decl.contains("glyph:") && decl.contains("AssetRef"),
            "{decl}"
        );
    }

    #[test]
    fn works_from_yaml() {
        let icons: Vec<Icon> =
            serde_saphyr::from_str("- assets/a.png\n- { glyph: mute }\n- { path: assets/b.png }\n")
                .unwrap();
        assert_eq!(icons.len(), 3);
    }
}
