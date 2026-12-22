use std::collections::BTreeMap;

use spil_platform::Platform;
use spil_protocol::{StateKeyDecl, StateType, StateValue};

pub(super) fn declarations() -> Vec<StateKeyDecl> {
    [
        ("os", StateType::String),
        ("focused_app", StateType::String),
        (
            "volume",
            StateType::Number {
                unit: None,
                min: Some(0.0),
                max: Some(1.0),
            },
        ),
        ("muted", StateType::Bool),
        ("audio_monitor", StateType::Bool),
        ("audio_mic", StateType::Bool),
        (
            "cache_bytes",
            StateType::Number {
                unit: Some("bytes".into()),
                min: Some(0.0),
                max: None,
            },
        ),
    ]
    .into_iter()
    .map(|(key, ty)| StateKeyDecl {
        key: key.into(),
        title: None,
        ty,
    })
    .collect()
}

pub(super) fn entries(
    platform: &Platform,
    os: &str,
    cache_bytes: usize,
) -> BTreeMap<String, StateValue> {
    let app = platform
        .focused_window()
        .current()
        .ok()
        .flatten()
        .map(|w| w.process_name)
        .filter(|s| s.len() <= 1024 && !s.trim().is_empty());
    let volume = platform
        .volume()
        .volume()
        .ok()
        .filter(|v| (0.0..=1.0).contains(v));
    let muted = platform.volume().is_muted().ok();
    let routes = platform.audio_out().routes().ok();
    BTreeMap::from([
        ("os".into(), StateValue::Known(os.into())),
        ("focused_app".into(), known(app)),
        ("volume".into(), known(volume)),
        ("muted".into(), known(muted)),
        ("audio_monitor".into(), known(routes.map(|r| r.0))),
        ("audio_mic".into(), known(routes.map(|r| r.1))),
        ("cache_bytes".into(), StateValue::Known(cache_bytes.into())),
    ])
}

fn known(value: Option<impl Into<serde_json::Value>>) -> StateValue {
    value.map_or(StateValue::Unknown, |v| StateValue::Known(v.into()))
}
