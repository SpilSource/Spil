use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use spil_protocol::{ActionDecl, ActionInvoke, SideEffect};

use super::{Error, Session};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Scene {
    #[schemars(length(min = 1))]
    scene: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Visibility {
    #[schemars(length(min = 1))]
    scene: String,
    #[schemars(length(min = 1))]
    source: String,
    visible: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Mute {
    #[schemars(length(min = 1))]
    input: String,
    muted: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Input {
    #[schemars(length(min = 1))]
    input: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Empty {}

const OUTPUTS: &[(&str, &str, &str)] = &[
    ("obs.stream.start", "Start streaming", "StartStream"),
    ("obs.stream.stop", "Stop streaming", "StopStream"),
    ("obs.stream.toggle", "Toggle streaming", "ToggleStream"),
    ("obs.record.start", "Start recording", "StartRecord"),
    ("obs.record.stop", "Stop recording", "StopRecord"),
    ("obs.record.toggle", "Toggle recording", "ToggleRecord"),
    (
        "obs.replay.start",
        "Start replay buffer",
        "StartReplayBuffer",
    ),
    ("obs.replay.stop", "Stop replay buffer", "StopReplayBuffer"),
    (
        "obs.replay.toggle",
        "Toggle replay buffer",
        "ToggleReplayBuffer",
    ),
    ("obs.replay.save", "Save replay", "SaveReplayBuffer"),
    (
        "obs.virtual_camera.start",
        "Start virtual camera",
        "StartVirtualCam",
    ),
    (
        "obs.virtual_camera.stop",
        "Stop virtual camera",
        "StopVirtualCam",
    ),
    (
        "obs.virtual_camera.toggle",
        "Toggle virtual camera",
        "ToggleVirtualCam",
    ),
];

fn declare<P: JsonSchema>(id: &str, title: &str, side_effect: SideEffect) -> ActionDecl {
    ActionDecl {
        id: id.into(),
        title: title.into(),
        description: None,
        params_schema: schema_for!(P).to_value(),
        side_effect,
    }
}

pub fn actions() -> Vec<ActionDecl> {
    let mut actions = vec![
        declare::<Scene>("obs.scene.switch", "Switch OBS scene", SideEffect::Local),
        declare::<Visibility>(
            "obs.source.visibility",
            "Set OBS source visibility",
            SideEffect::Local,
        ),
        declare::<Mute>("obs.mute.set", "Set OBS input mute", SideEffect::Local),
        declare::<Input>(
            "obs.mute.toggle",
            "Toggle OBS input mute",
            SideEffect::Local,
        ),
    ];
    actions.extend(OUTPUTS.iter().map(|&(id, title, _)| {
        let effect = if id.starts_with("obs.stream.") {
            SideEffect::Network
        } else {
            SideEffect::Local
        };
        declare::<Empty>(id, title, effect)
    }));
    actions
}

fn parse<P: DeserializeOwned>(params: Value) -> Result<P, Error> {
    if !params.is_object() {
        return Err(Error::Invalid);
    }
    serde_json::from_value(params).map_err(|_| Error::Invalid)
}

fn name(value: String) -> Result<String, Error> {
    if value.is_empty() {
        Err(Error::Invalid)
    } else {
        Ok(value)
    }
}

pub(super) async fn invoke(session: &mut Session, action: ActionInvoke) -> Result<(), Error> {
    let params = action.params;
    let (method, data) = match action.action.as_str() {
        "obs.scene.switch" => {
            let scene = name(parse::<Scene>(params)?.scene)?;
            ("SetCurrentProgramScene", json!({"sceneName":scene}))
        }
        "obs.source.visibility" => {
            let item = parse::<Visibility>(params)?;
            let scene = name(item.scene)?;
            let source = name(item.source)?;
            let found = session
                .request(
                    "GetSceneItemId",
                    json!({"sceneName":scene, "sourceName":source}),
                )
                .await?;
            let id = found["sceneItemId"].as_u64().ok_or(Error::Protocol)?;
            (
                "SetSceneItemEnabled",
                json!({"sceneName":scene, "sceneItemId":id, "sceneItemEnabled":item.visible}),
            )
        }
        "obs.mute.set" => {
            let mute = parse::<Mute>(params)?;
            let input = name(mute.input)?;
            (
                "SetInputMute",
                json!({"inputName":input, "inputMuted":mute.muted}),
            )
        }
        "obs.mute.toggle" => {
            let input = name(parse::<Input>(params)?.input)?;
            ("ToggleInputMute", json!({"inputName":input}))
        }
        id => {
            parse::<Empty>(params)?;
            let &(_, _, request) = OUTPUTS
                .iter()
                .find(|&&(action, _, _)| action == id)
                .ok_or(Error::Invalid)?;
            (request, json!({}))
        }
    };
    session.request(method, data).await?;
    Ok(())
}
