#![allow(clippy::unwrap_used)]

use serde_json::json;
use spil_model::config::{Config, ValidationKind};
use spil_model::surface::{SurfaceLayout, SurfaceLayoutError, SurfaceLayouts};
use ts_rs::TS;

#[test]
fn device_replaces_the_whole_kind_layout_and_matching_is_exact() {
    let layouts: SurfaceLayouts = serde_saphyr::from_str(
        r#"
"kind:pad":
  profile: desk
  pages:
    main:
      F1: mute
      F2: light
"device:pad-2":
  pages:
    main:
      F1: light
"#,
    )
    .unwrap();
    assert!(!layouts.is_empty());
    let device = layouts.select("pad-2", "pad");
    assert_eq!(device, Some(&layouts.0["device:pad-2"]));
    assert_eq!(layouts.select("pad-2", "other"), device);
    assert_eq!(layouts.select("PAD-2", "pad"), Some(&layouts.0["kind:pad"]));
    assert_eq!(layouts.select("pad", "pad-2"), None);
    assert!(SurfaceLayouts::default().is_empty());

    let config: Config = serde_json::from_value(json!({
        "profiles": {"desk": {"id": "desk", "home": "main"}},
        "pages": {"main": {"id": "main"}},
        "buttons": {"mute": {"id": "mute"}, "light": {"id": "light"}}
    }))
    .unwrap();
    assert_eq!(layouts.validate(&config), Ok(()));
    let yaml = serde_saphyr::to_string(&layouts).unwrap();
    assert_eq!(
        serde_saphyr::from_str::<SurfaceLayouts>(&yaml).unwrap(),
        layouts
    );
}

#[test]
fn transparent_map_omits_defaults_and_rejects_misspelled_fields_and_bad_ids() {
    let value = json!({"kind:keys": {"profile": "desk"}, "device:backup": {}});
    let layouts: SurfaceLayouts = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(layouts).unwrap(), value);
    for bad in [
        json!({"profiles": "desk"}),
        json!({"profile": "Bad"}),
        json!({"pages": {"Bad": {}}}),
        json!({"pages": {"main": {"F1": "Bad"}}}),
    ] {
        assert!(
            serde_json::from_value::<SurfaceLayout>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn validation_reports_all_broken_references_with_selector_and_control_context() {
    let layouts: SurfaceLayouts = serde_json::from_value(json!({
        "kind:pad": {"profile": "desk", "pages": {"main": {"F1": "mute", "F2": "light"}}},
        "device:backup": {"pages": {"tools": {}}}
    }))
    .unwrap();
    let result = layouts.validate(&Config::default());
    assert!(result.is_err());
    let errors = result.unwrap_err();
    assert_eq!(errors.len(), 5);
    assert_eq!(errors[0].location, "surfaces/device:backup");
    assert!(
        errors[1..]
            .iter()
            .all(|e| e.location == "surfaces/kind:pad")
    );
    assert!(matches!(&errors[1].kind, ValidationKind::Surface(
        SurfaceLayoutError::UnknownProfile(id)) if id.as_str() == "desk"));
    assert!(matches!(&errors[2].kind, ValidationKind::Surface(
        SurfaceLayoutError::UnknownPage(id)) if id.as_str() == "main"));
    assert!(matches!(&errors[3].kind, ValidationKind::Surface(
        SurfaceLayoutError::UnknownButton { page, control, button })
        if page.as_str() == "main" && control == "F1" && button.as_str() == "mute"));
    assert!(errors[4].to_string().contains("F2"));
}

#[test]
fn malformed_selectors_and_unusable_control_ids_are_located() {
    for key in [
        "pad",
        "type:pad",
        "kind:",
        "device: ",
        "kind: pad",
        "device:x\n",
    ] {
        let layouts = SurfaceLayouts([(key.into(), SurfaceLayout::default())].into());
        let result = layouts.validate(&Config::default());
        assert!(result.is_err(), "{key:?}");
        assert!(matches!(
            result.unwrap_err()[0].kind,
            ValidationKind::Surface(SurfaceLayoutError::InvalidSelector)
        ));
    }
    let config: Config = serde_json::from_value(json!({
        "pages": {"main": {"id": "main"}}, "buttons": {"mute": {"id": "mute"}}
    }))
    .unwrap();
    for id in ["", " ", "F1\n", &"x".repeat(129)] {
        let layouts: SurfaceLayouts = serde_json::from_value(json!({
            "kind:pad": {"pages": {"main": {(id): "mute"}}}
        }))
        .unwrap();
        let result = layouts.validate(&config);
        assert!(result.is_err(), "{id:?}");
        assert!(
            matches!(&result.unwrap_err()[0].kind, ValidationKind::Surface(
            SurfaceLayoutError::InvalidControl { page, control })
            if page.as_str() == "main" && control == id)
        );
    }
}

#[test]
fn schema_and_typescript_describe_a_map_of_optional_layout_fields() {
    let schema = serde_json::to_value(schemars::schema_for!(SurfaceLayouts)).unwrap();
    assert_eq!(
        schema["additionalProperties"]["$ref"],
        "#/$defs/SurfaceLayout"
    );
    assert!(schema["propertyNames"]["pattern"].is_string());
    assert_eq!(
        schema["$defs"]["SurfaceLayout"]["additionalProperties"],
        false
    );
    let cfg = ts_rs::Config::default();
    assert!(SurfaceLayouts::inline(&cfg).contains("SurfaceLayout"));
    let ts = SurfaceLayout::inline(&cfg);
    assert!(
        ts.contains("profile?: ProfileId") && ts.contains("pages?:") && ts.contains("ButtonId"),
        "{ts}"
    );
}
