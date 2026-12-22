use std::time::Duration;

use schemars::{JsonSchema, schema_for};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use spil_platform::{Capability, Key, KeyChord, Platform};
use spil_protocol::{ActionDecl, ActionInvoke, AssetHash, SideEffect};

use super::{AgentError, Runtime, shell};

mod params;
use params::*;

pub(super) fn declarations(platform: &Platform, shell: bool, input: bool) -> Vec<ActionDecl> {
    let supported = platform.capabilities();
    let mut actions = Vec::new();
    if supported.contains(Capability::AudioOut) {
        actions.push(declare::<Play>(
            "audio.play",
            "Play sound",
            SideEffect::Local,
        ));
    }
    if supported.contains(Capability::Media) {
        for (id, title) in [
            ("media.play_pause", "Play / pause"),
            ("media.stop", "Stop"),
            ("media.next", "Next track"),
            ("media.previous", "Previous track"),
        ] {
            actions.push(declare::<Empty>(id, title, SideEffect::Local));
        }
    }
    if supported.contains(Capability::Volume) {
        actions.push(declare::<Level>(
            "volume.set",
            "Set volume",
            SideEffect::Local,
        ));
        actions.push(declare::<Mute>(
            "volume.mute",
            "Set mute",
            SideEffect::Local,
        ));
        if platform.volume().supports_app_volume() {
            actions.push(declare::<AppLevel>(
                "volume.app_set",
                "Set app volume",
                SideEffect::Local,
            ));
            actions.push(declare::<AppMute>(
                "volume.app_mute",
                "Set app mute",
                SideEffect::Local,
            ));
        }
    }
    if shell {
        actions.push(declare::<Script>(
            "shell.run",
            "Run shell command",
            SideEffect::Shell,
        ));
    }
    if input {
        actions.push(declare::<Text>(
            "input.text",
            "Type text",
            SideEffect::Input,
        ));
        actions.push(declare::<Chord>(
            "input.chord",
            "Press key chord",
            SideEffect::Input,
        ));
    }
    actions
}

fn declare<P: JsonSchema>(id: &str, title: &str, side_effect: SideEffect) -> ActionDecl {
    ActionDecl {
        id: id.into(),
        title: title.into(),
        description: None,
        params_schema: schema_for!(P).to_value(),
        side_effect,
    }
}

fn parse<P: DeserializeOwned>(params: &Value) -> Result<P, AgentError> {
    if !params.is_object() {
        return Err(AgentError::Invalid);
    }
    P::deserialize(params).map_err(|_| AgentError::Invalid)
}

pub(super) struct Playback {
    pub hash: AssetHash,
    pub monitor: f32,
    pub mic: f32,
    pub duck: bool,
}

pub(super) fn playback(params: &Value) -> Result<Playback, AgentError> {
    // Serde also accepts positional structs and externally tagged unit variants.
    if !params["sound"].is_object() || params.get("route").is_some_and(|r| !r.is_string()) {
        return Err(AgentError::Invalid);
    }
    let play = parse::<Play>(params)?;
    let mut monitor = level(play.monitor)?;
    let mut mic = level(play.mic)?;
    match play.route {
        Route::Both => (),
        Route::Monitor => mic = 0.0,
        Route::Mic => monitor = 0.0,
    }
    Ok(Playback {
        hash: play.sound.asset,
        monitor,
        mic,
        duck: play.duck,
    })
}

pub(super) fn dispatch(
    runtime: &Runtime,
    action: &ActionInvoke,
    started: std::time::Instant,
) -> Result<(), AgentError> {
    let platform = &runtime.platform;
    let params = &action.params;
    let review = |value: String| {
        runtime
            .policy
            .authorize(&runtime.os, action, &value, started)
    };
    match action.action.as_str() {
        "media.play_pause" => {
            parse::<Empty>(params)?;
            platform.media().play_pause()
        }
        "media.stop" => {
            parse::<Empty>(params)?;
            platform.media().stop()
        }
        "media.next" => {
            parse::<Empty>(params)?;
            platform.media().next()
        }
        "media.previous" => {
            parse::<Empty>(params)?;
            platform.media().previous()
        }
        "volume.set" => platform
            .volume()
            .set_volume(level(parse::<Level>(params)?.level)?),
        "volume.mute" => platform.volume().set_muted(parse::<Mute>(params)?.muted),
        "volume.app_set" => {
            let AppLevel { app, level: value } = parse(params)?;
            platform
                .volume()
                .set_app_volume(app_name(&app)?, level(value)?)
        }
        "volume.app_mute" => {
            let AppMute { app, muted } = parse(params)?;
            platform.volume().set_app_muted(app_name(&app)?, muted)
        }
        "shell.run" => {
            let Script { command } = parse(params)?;
            if command.trim().is_empty() {
                return Err(AgentError::Invalid);
            }
            review(quoted(&command)?)?;
            let command = platform
                .shell()
                .command(&command)
                .map_err(|_| AgentError::Failed)?;
            return shell::run(command, Duration::from_secs(20));
        }
        "input.text" => {
            let Text { text } = parse(params)?;
            review(quoted(&text)?)?;
            platform.input().type_text(&text)
        }
        "input.chord" => {
            let Chord { chord } = parse(params)?;
            review(describe_chord(&chord, &params["chord"])?)?;
            platform.input().press_chord(&chord)
        }
        _ => return Err(AgentError::Unavailable),
    }
    .map_err(|_| AgentError::Failed)
}

fn level(value: f64) -> Result<f32, AgentError> {
    if !(0.0..=1.0).contains(&value) {
        return Err(AgentError::Invalid);
    }
    Ok(value as f32)
}

fn app_name(app: &str) -> Result<&str, AgentError> {
    if app.trim().is_empty() || app.chars().count() > 128 || app.chars().any(char::is_control) {
        return Err(AgentError::Invalid);
    }
    Ok(app)
}

fn quoted(value: &str) -> Result<String, AgentError> {
    if !(1..=REVIEW_LENGTH).contains(&value.len())
        || !value.bytes().all(|b| (b' '..=b'~').contains(&b))
    {
        return Err(AgentError::Invalid);
    }
    Ok(json!(value).to_string())
}

fn describe_chord(chord: &KeyChord, raw: &Value) -> Result<String, AgentError> {
    // KeyChord normalizes duplicate modifiers and ignores unknown fields on deserialization.
    let modifiers = raw["modifiers"].as_array().ok_or(AgentError::Invalid)?;
    if raw.as_object().is_none_or(|o| o.len() != 2)
        || modifiers.len() != chord.modifiers().count()
        || raw["key"] != json!(chord.key())
    {
        return Err(AgentError::Invalid);
    }
    let mut display = String::new();
    for modifier in modifiers {
        display.push_str(modifier.as_str().ok_or(AgentError::Invalid)?);
        display.push('+');
    }
    match chord.key() {
        Key::Char(c) => display.push_str(&quoted(&c.to_string())?),
        Key::Named(key) => display.push_str(&format!("named {}", json!(key))),
    }
    Ok(display)
}
