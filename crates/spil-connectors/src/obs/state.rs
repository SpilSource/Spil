use std::{collections::BTreeMap, sync::Arc};

use serde_json::{Value, json};
use spil_protocol::{StateKeyDecl, StateType, StateValue};

use super::{Error, Publisher, Session};

pub fn keys() -> Vec<StateKeyDecl> {
    [
        ("obs.scene", "OBS program scene", StateType::String),
        ("obs.scenes", "OBS scenes (JSON list)", StateType::String),
        ("obs.streaming", "OBS streaming", StateType::Bool),
        ("obs.recording", "OBS recording", StateType::Bool),
        ("obs.muted", "OBS Mic/Aux muted", StateType::Bool),
    ]
    .into_iter()
    .map(|(key, title, ty)| StateKeyDecl {
        key: key.into(),
        title: Some(title.into()),
        ty,
    })
    .collect()
}

#[derive(Default)]
pub(super) struct State {
    values: Arc<BTreeMap<String, StateValue>>,
    mic: Option<String>,
    publisher: Option<Publisher>,
    pub(super) refresh: bool,
}

impl Session {
    pub(super) async fn snapshot(&mut self) -> Result<(), Error> {
        // Fold events into the working copy while querying OBS; never expose a
        // partial initial snapshot or a mixture of two scene collections.
        let publisher = self.state.publisher.take();
        self.state.refresh = false;
        let scenes = self.request("GetSceneList", json!({})).await?;
        let current = match scenes.get("currentProgramSceneName") {
            Some(Value::Null) => None,
            Some(Value::String(name)) => Some(name.as_str()),
            _ => return Err(Error::Protocol),
        };
        self.state.set_optional("obs.scene", current);
        self.state.scenes(&scenes)?;
        for (method, key) in [
            ("GetStreamStatus", "obs.streaming"),
            ("GetRecordStatus", "obs.recording"),
        ] {
            let status = self.request(method, json!({})).await?;
            self.state.set(key, boolean(&status["outputActive"])?);
        }
        let inputs = self.request("GetSpecialInputs", json!({})).await?;
        self.state.mic = inputs["mic1"].as_str().map(str::to_owned);
        let muted = if let Some(input) = &self.state.mic {
            match self
                .request("GetInputMute", json!({"inputName":input}))
                .await
            {
                Ok(data) => Some(boolean(&data["inputMuted"])?),
                // The device may disappear between discovery and the mute read.
                Err(Error::Rejected(..)) => None,
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        self.state.set_optional("obs.muted", muted);
        if let Some(publisher) = publisher {
            self.state.publish_to(publisher);
        }
        Ok(())
    }
}

impl State {
    pub(super) fn publish_to(&mut self, publisher: Publisher) {
        self.publisher = Some(publisher);
        self.publish();
    }

    fn publish(&self) {
        if let Some(tx) = &self.publisher {
            tx.send_if_modified(|current| {
                if current.as_ref() == Some(&self.values) {
                    return false;
                }
                *current = Some(self.values.clone());
                true
            });
        }
    }

    fn set(&mut self, key: &str, value: impl Into<Value>) {
        self.set_optional(key, Some(value));
    }

    fn set_optional(&mut self, key: &str, value: Option<impl Into<Value>>) {
        let state = value.map_or(StateValue::Unknown, |value| StateValue::Known(value.into()));
        Arc::make_mut(&mut self.values).insert(key.into(), state);
    }

    fn scenes(&mut self, data: &Value) -> Result<(), Error> {
        let scenes = data["scenes"].as_array().ok_or(Error::Protocol)?;
        let names = scenes
            .iter()
            .map(|scene| text(&scene["sceneName"]))
            .collect::<Result<Vec<_>, _>>()?;
        // Spil state declarations have no array type. JSON preserves punctuation in names.
        self.set("obs.scenes", json!(names).to_string());
        Ok(())
    }

    pub(super) fn event(&mut self, data: Value) -> Result<(), Error> {
        let fields = &data["eventData"];
        match text(&data["eventType"])? {
            "CurrentProgramSceneChanged" => self.set("obs.scene", text(&fields["sceneName"])?),
            "SceneListChanged" => self.scenes(fields)?,
            "StreamStateChanged" => self.set("obs.streaming", boolean(&fields["outputActive"])?),
            "RecordStateChanged" => self.set("obs.recording", boolean(&fields["outputActive"])?),
            "InputMuteStateChanged" if Some(text(&fields["inputName"])?) == self.mic.as_deref() => {
                self.set("obs.muted", boolean(&fields["inputMuted"])?);
            }
            "InputCreated"
            | "InputRemoved"
            | "InputNameChanged"
            | "SceneNameChanged"
            | "CurrentSceneCollectionChanged" => self.refresh = true,
            // OBS disallows requests while changing collections. Invalidate any
            // scene item ID resolved against the outgoing collection as well.
            "CurrentSceneCollectionChanging" | "ExitStarted" => return Err(Error::Offline),
            _ => return Ok(()),
        }
        self.publish();
        Ok(())
    }
}

fn text(value: &Value) -> Result<&str, Error> {
    value.as_str().ok_or(Error::Protocol)
}

fn boolean(value: &Value) -> Result<bool, Error> {
    value.as_bool().ok_or(Error::Protocol)
}
