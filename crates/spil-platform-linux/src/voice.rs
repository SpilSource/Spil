use serde_json::Value;
use spil_platform::PlatformError;

use crate::command::Tool;

pub(super) struct Voice {
    pub(super) dump: Option<Tool>,
    pub(super) mixer: Option<Tool>,
}

// Node IDs are reusable. Check the original serial before touching a
// stream again, especially on restore after a long sound.
fn voice_node(dump: &Tool) -> Result<(u32, u64), PlatformError> {
    let graph: Vec<Value> = serde_json::from_str(&dump.output(&["-N"])?)
        .map_err(|_| PlatformError::Unavailable("invalid PipeWire graph".into()))?;
    let mut nodes = graph.iter().filter_map(|node| {
        let props = &node["info"]["props"];
        if props["node.name"] != "spil-voice" || props["media.class"] != "Stream/Input/Audio" {
            return None;
        }
        Some((
            u32::try_from(node["id"].as_u64()?).ok()?,
            props["object.serial"].as_u64()?,
        ))
    });
    match (nodes.next(), nodes.next()) {
        (Some(node), None) => Ok(node),
        _ => Err(PlatformError::Unavailable(
            "expected one spil-voice stream".into(),
        )),
    }
}

impl spil_audio::Voice for Voice {
    fn duck(
        &self,
        _: &str,
        play: &mut dyn FnMut() -> Result<(), PlatformError>,
    ) -> Result<(), PlatformError> {
        let (Some(dump), Some(mixer)) = (&self.dump, &self.mixer) else {
            return Err(PlatformError::Unavailable(
                "ducking requires pw-dump and wpctl".into(),
            ));
        };
        let voice = voice_node(dump)?;
        let id = voice.0.to_string();
        let check = || {
            if voice_node(dump)? == voice {
                Ok(())
            } else {
                Err(PlatformError::Unavailable("voice stream changed".into()))
            }
        };
        let read = || {
            check()?;
            let output = mixer.output(&["get-volume", &id])?;
            output
                .strip_prefix("Volume: ")
                .and_then(|v| v.split_whitespace().next())
                .and_then(|v| v.parse::<f32>().ok())
                .ok_or_else(|| PlatformError::Unavailable("invalid voice volume".into()))
        };
        let write = |level: f32| {
            check()?;
            mixer.run(&["set-volume", &id, &level.abs().to_string()])
        };
        spil_audio::ducked(read, write, play)
    }
}
