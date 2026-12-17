use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

use serde::Deserialize;
use spil_platform::{Capability, PlatformError, Volume};

use crate::command::Tool;

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

// An explicit server prevents libpulse from spawning a daemon during discovery.
pub(super) fn pulse_server() -> Option<OsString> {
    if let Some(server) = env::var_os("PULSE_SERVER").filter(|s| !s.is_empty()) {
        return Some(server);
    }
    let runtime = env::var_os("PULSE_RUNTIME_PATH")
        .map(PathBuf::from)
        .or_else(|| env::var_os("XDG_RUNTIME_DIR").map(|dir| PathBuf::from(dir).join("pulse")))?;
    runtime
        .is_absolute()
        .then(|| runtime.join("native").into_os_string())
}

pub(super) struct Mixer {
    wpctl: Tool,
    pactl: Option<Tool>,
}

impl Mixer {
    pub(super) fn probe(wpctl: Tool, pactl: Option<Tool>) -> Option<Self> {
        let mut mixer = Self { wpctl, pactl: None };
        mixer.master().ok()?;
        mixer.pactl = pactl.filter(|tool| streams(tool).is_ok());
        Some(mixer)
    }

    fn master(&self) -> Result<(f32, bool), PlatformError> {
        let output = self.wpctl.output(&["get-volume", SINK])?;
        let invalid = || PlatformError::Unavailable("invalid wpctl volume".into());
        let value = output.trim().strip_prefix("Volume: ").ok_or_else(invalid)?;
        let muted_level = value.strip_suffix(" [MUTED]");
        let level = muted_level
            .unwrap_or(value)
            .parse::<f32>()
            .map_err(|_| invalid())?;
        if !level.is_finite() || level < 0.0 {
            return Err(invalid());
        }
        // WirePlumber permits output amplification above 100%.
        Ok((level.min(1.0), muted_level.is_some()))
    }

    fn set_app(&self, app: &str, action: &str, value: &str) -> Result<(), PlatformError> {
        let pactl = self.pactl.as_ref().ok_or(PlatformError::Unsupported {
            capability: Capability::Volume,
        })?;
        if app.trim().is_empty() {
            return Err(PlatformError::InvalidArgument(
                "empty application name".into(),
            ));
        }
        let mut matched = false;
        for stream in streams(pactl)? {
            let props = stream.properties;
            if [props.binary, props.name, props.id]
                .into_iter()
                .flatten()
                .any(|name| name.eq_ignore_ascii_case(app))
            {
                pactl.run(&[action, &stream.index.to_string(), value])?;
                matched = true;
            }
        }
        if !matched {
            return Err(PlatformError::Unavailable(
                "no matching audio stream".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Stream {
    index: u32,
    properties: Properties,
}

#[derive(Deserialize)]
struct Properties {
    #[serde(rename = "application.process.binary")]
    binary: Option<String>,
    #[serde(rename = "application.name")]
    name: Option<String>,
    #[serde(rename = "application.id")]
    id: Option<String>,
}

fn streams(pactl: &Tool) -> Result<Vec<Stream>, PlatformError> {
    let output = pactl.output(&["--format=json", "list", "sink-inputs"])?;
    serde_json::from_str(&output)
        .map_err(|_| PlatformError::Unavailable("invalid pactl sink inputs".into()))
}

fn checked(level: f32) -> Result<f32, PlatformError> {
    if !(0.0..=1.0).contains(&level) {
        return Err(PlatformError::InvalidArgument(
            "volume must be in 0..=1".into(),
        ));
    }
    // In pactl a leading minus (even -0%) requests a relative adjustment.
    Ok(level.abs())
}

impl Volume for Mixer {
    fn volume(&self) -> Result<f32, PlatformError> {
        Ok(self.master()?.0)
    }

    fn is_muted(&self) -> Result<bool, PlatformError> {
        Ok(self.master()?.1)
    }

    fn set_volume(&self, level: f32) -> Result<(), PlatformError> {
        self.wpctl
            .run(&["set-volume", SINK, &checked(level)?.to_string()])
    }

    fn set_muted(&self, muted: bool) -> Result<(), PlatformError> {
        self.wpctl
            .run(&["set-mute", SINK, if muted { "1" } else { "0" }])
    }

    fn supports_app_volume(&self) -> bool {
        self.pactl.is_some()
    }

    fn set_app_volume(&self, app: &str, level: f32) -> Result<(), PlatformError> {
        let percent = format!("{}%", checked(level)? * 100.0);
        self.set_app(app, "set-sink-input-volume", &percent)
    }

    fn set_app_muted(&self, app: &str, muted: bool) -> Result<(), PlatformError> {
        self.set_app(app, "set-sink-input-mute", if muted { "1" } else { "0" })
    }
}
