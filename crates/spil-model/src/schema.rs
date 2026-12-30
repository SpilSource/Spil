use schemars::{Schema, schema_for};
use ts_rs::TS;

use crate::asset::AssetLockFile;
use crate::button::Button;
use crate::config::Config;
use crate::connector::Connector;
use crate::context::Context;
use crate::links::{TemplateLink, TemplateLock};
use crate::machine::{AppAliases, MachineGroup};
use crate::page::Page;
use crate::profile::Profile;
use crate::surface::SurfaceLayouts;
use std::collections::BTreeMap;

/// JSON Schemas for each kind of config file, keyed by the file kind.
///
/// `contexts` and `machines` are lists of objects, so their schema is an array.
pub fn json_schemas() -> Vec<(&'static str, Schema)> {
    vec![
        ("button", titled(schema_for!(Button), "Button")),
        ("page", titled(schema_for!(Page), "Page")),
        ("profile", titled(schema_for!(Profile), "Profile")),
        ("connector", titled(schema_for!(Connector), "Connector")),
        ("contexts", titled(schema_for!(Vec<Context>), "Contexts")),
        (
            "machines",
            titled(schema_for!(Vec<MachineGroup>), "Machines"),
        ),
        ("app-aliases", titled(schema_for!(AppAliases), "AppAliases")),
        (
            "templates",
            titled(schema_for!(BTreeMap<String,TemplateLink>), "TemplateLinks"),
        ),
        (
            "template",
            titled(
                schema_for!(crate::template::TemplateManifest),
                "TemplateManifest",
            ),
        ),
        (
            "spil.lock",
            titled(schema_for!(BTreeMap<String,TemplateLock>), "TemplateLocks"),
        ),
        (
            "surfaces",
            titled(schema_for!(SurfaceLayouts), "SurfaceLayouts"),
        ),
        (
            "assets.lock",
            titled(schema_for!(AssetLockFile), "AssetLockFile"),
        ),
    ]
}

fn titled(mut schema: Schema, title: &str) -> Schema {
    schema.insert("title".to_owned(), title.into());
    schema
}

/// Writes TypeScript declarations for every root config type and its dependencies.
pub fn export_typescript(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    Config::export_all(cfg)?;
    crate::template::TemplateManifest::export_all(cfg)?;
    Button::export_all(cfg)?;
    Page::export_all(cfg)?;
    Profile::export_all(cfg)?;
    Connector::export_all(cfg)?;
    Context::export_all(cfg)?;
    MachineGroup::export_all(cfg)?;
    AppAliases::export_all(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicU32, Ordering};

    fn find(kind: &str) -> Value {
        let (_, schema) = json_schemas()
            .into_iter()
            .find(|(k, _)| *k == kind)
            .unwrap_or_else(|| panic!("no {kind}"));
        serde_json::to_value(schema).unwrap()
    }

    #[test]
    fn exposes_every_config_kind_with_schema_and_title() {
        let kinds: Vec<_> = json_schemas().into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            kinds,
            [
                "button",
                "page",
                "profile",
                "connector",
                "contexts",
                "machines",
                "app-aliases",
                "templates",
                "template",
                "spil.lock",
                "surfaces",
                "assets.lock"
            ]
        );
        for kind in kinds {
            let s = find(kind);
            assert!(s["$schema"].is_string(), "{kind}");
            assert!(s["title"].is_string(), "{kind}");
        }
    }

    #[test]
    fn connector_schema_is_a_closed_union_with_typed_credentials() {
        let schema = find("connector");
        let variants = schema["oneOf"].as_array().unwrap();
        assert_eq!(variants.len(), 4);
        for variant in variants {
            assert_eq!(variant["additionalProperties"], false);
            let properties = &variant["properties"];
            assert_eq!(properties["id"]["pattern"], "^[a-z0-9][a-z0-9_-]*$");
            match properties["type"]["const"].as_str().unwrap() {
                "external" | "home_assistant" => {
                    assert_eq!(properties["token"]["$ref"], "#/$defs/SecretRef");
                }
                "webhook" => {
                    assert_eq!(properties["secrets"]["uniqueItems"], true);
                    assert_eq!(properties["secrets"]["items"]["$ref"], "#/$defs/SecretRef")
                }
                "wake_on_lan" => assert_eq!(
                    properties["members"]["additionalProperties"]["$ref"],
                    "#/$defs/WakeTarget"
                ),
                other => panic!("unexpected connector: {other}"),
            }
        }
    }

    #[test]
    fn button_schema_describes_its_properties() {
        let s = find("button");
        let props = s["properties"].as_object().unwrap();
        for key in [
            "actions",
            "press_policy",
            "icon",
            "label",
            "active_when",
            "variants",
        ] {
            assert!(props.contains_key(key), "{key}");
        }
        assert_eq!(s["additionalProperties"], json!(false));
    }

    #[test]
    fn collection_schemas_are_arrays_or_objects() {
        assert_eq!(find("contexts")["type"], json!("array"));
        assert_eq!(find("machines")["type"], json!("array"));
        assert_eq!(find("app-aliases")["type"], json!("object"));
        assert_eq!(find("contexts")["title"], json!("Contexts"));
    }

    #[test]
    fn icon_schema_accepts_every_asset_shape_and_glyph() {
        let s = serde_json::to_string(&find("button")).unwrap();
        for needle in ["glyph", "asset", "url", "path", "sha256"] {
            assert!(s.contains(needle), "{needle}");
        }
    }

    fn collect(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                collect(&path, out);
            } else {
                out.push((
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read_to_string(&path).unwrap(),
                ));
            }
        }
    }

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn typescript_export_covers_roots_and_never_uses_any() {
        let dir = std::env::temp_dir().join(format!(
            "spil-model-ts-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let cfg = ts_rs::Config::default().with_out_dir(&dir);
        let result = export_typescript(&cfg);
        let mut files = Vec::new();
        collect(&dir, &mut files);
        let _ = std::fs::remove_dir_all(&dir);
        result.unwrap();
        for name in [
            "Button.ts",
            "Page.ts",
            "Profile.ts",
            "Connector.ts",
            "WakeTarget.ts",
            "SecretRef.ts",
            "Context.ts",
            "MachineGroup.ts",
            "AppAliases.ts",
            "Config.ts",
            "Condition.ts",
            "Icon.ts",
            "ActionStep.ts",
            "AssetRef.ts",
        ] {
            assert!(
                files.iter().any(|(n, _)| n == name),
                "{name} missing from {:?}",
                files.iter().map(|f| &f.0).collect::<Vec<_>>()
            );
        }
        for (name, body) in &files {
            assert!(
                !body.contains(": any") && !body.contains("<any>") && !body.contains("any[]"),
                "{name} uses any:\n{body}"
            );
        }
    }
}
