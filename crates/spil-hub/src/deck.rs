use std::collections::BTreeMap;

use serde_json::{Value, json};
use spil_model::button::{ActionStep, Button, Icon};
use spil_model::condition::{Lookup, StateLookup};
use spil_protocol::render::{Activity, Tone};
use spil_protocol::{
    ActionInvoke, ControlContent, InvocationId, RichButton, StatePath, StateSnapshot, StateValue,
};

const SOURCE: &str = "mock";

// Control order, glyph/state key, active tone and mock starting value.
const LAYOUT: [(&str, &str, Tone, bool); 12] = [
    ("Microphone", "mic", Tone::Positive, false),
    ("Camera", "camera", Tone::Positive, true),
    ("Share screen", "monitor", Tone::Accent, false),
    ("Record", "record", Tone::Danger, false),
    ("Studio lights", "sun", Tone::Warning, true),
    ("Desk lamp", "lamp", Tone::Warning, false),
    ("Focus", "moon", Tone::Accent, false),
    ("Music", "music", Tone::Accent, true),
    ("Live", "radio", Tone::Danger, false),
    ("Chat", "chat", Tone::Positive, false),
    ("Headphones", "headphones", Tone::Accent, false),
    ("Be right back", "coffee", Tone::Warning, false),
];

#[derive(Debug, thiserror::Error)]
pub enum DeckError {
    #[error("invalid built-in button: {0}")]
    Config(#[from] serde_json::Error),
    #[error("expected a mock toggle with a configured key")]
    InvalidAction,
    #[error("mock state unavailable for `{0}`")]
    Unavailable(String),
}

#[derive(Debug)]
pub(crate) struct Deck {
    buttons: Vec<(Button, Tone)>,
    connector: Box<dyn Connector>,
}

impl Deck {
    pub(crate) fn index(key: &str) -> Option<usize> {
        LAYOUT.iter().position(|(_, id, _, _)| *id == key)
    }

    pub(crate) fn button_id(index: usize) -> Option<&'static str> {
        LAYOUT.get(index).map(|(_, key, _, _)| *key)
    }

    pub(crate) fn new() -> Result<Self, DeckError> {
        let mut buttons = Vec::with_capacity(LAYOUT.len());
        let mut entries = BTreeMap::new();
        for (label, key, tone, on) in LAYOUT {
            let path = format!("{SOURCE}.{key}");
            let button = serde_json::from_value(json!({
                "id": key,
                "label": label,
                "icon": { "glyph": key },
                "actions": [{ "connector": SOURCE, "action": "toggle", "params": { "key": key } }],
                "active_when": { "state": path, "eq": true },
                "available_when": { "state": path, "in": [true, false] }
            }))?;
            buttons.push((button, tone));
            entries.insert(key.to_owned(), StateValue::Known(Value::Bool(on)));
        }
        Ok(Self {
            buttons,
            connector: Box::new(MockConnector { entries }),
        })
    }

    pub(crate) fn initial(&self) -> StateSnapshot {
        self.connector.initial()
    }

    pub(crate) fn action(&self, index: usize, id: InvocationId) -> Option<ActionInvoke> {
        let (button, _) = self.buttons.get(index)?;
        let [ActionStep::Invoke(step)] = button.actions.as_slice() else {
            return None;
        };
        Some(ActionInvoke {
            invocation: id,
            action: step.action.clone(),
            params: Value::Object(step.params.clone().into_iter().collect()),
        })
    }

    pub(crate) fn invoke(
        &self,
        action: &ActionInvoke,
        state: &StateSnapshot,
    ) -> Result<BTreeMap<String, StateValue>, DeckError> {
        self.connector.invoke(action, state)
    }

    pub(crate) fn render(
        &self,
        index: usize,
        state: &StateSnapshot,
        activity: Activity,
    ) -> ControlContent {
        let Some((button, tone)) = self.buttons.get(index) else {
            return ControlContent::Clear;
        };
        let state = SnapshotLookup(state);
        let active = button
            .active_when
            .as_ref()
            .is_some_and(|c| c.evaluate(&state).is_active());
        let available = button
            .available_when
            .as_ref()
            .is_none_or(|c| c.evaluate(&state).is_active());
        ControlContent::Rich(RichButton {
            label: button
                .label
                .as_ref()
                .map_or_else(|| button.id.to_string(), |label| label.render(&state)),
            icon: match &button.icon {
                Some(Icon::Glyph(name)) => Some(name.to_string()),
                _ => None,
            },
            tone: if active { *tone } else { Tone::Neutral },
            active,
            available,
            activity,
        })
    }
}

struct SnapshotLookup<'a>(&'a StateSnapshot);

impl StateLookup for SnapshotLookup<'_> {
    fn lookup(&self, path: &StatePath) -> Lookup<'_> {
        if path.source() != self.0.stream.as_str() {
            return Lookup::Unknown;
        }
        match self.0.entries.get(path.key()) {
            Some(StateValue::Known(value)) => Lookup::Value(value),
            Some(StateValue::Unknown) => Lookup::Unknown,
            None => Lookup::Absent,
        }
    }
}

trait Connector: std::fmt::Debug + Send + Sync {
    fn initial(&self) -> StateSnapshot;
    fn invoke(
        &self,
        action: &ActionInvoke,
        state: &StateSnapshot,
    ) -> Result<BTreeMap<String, StateValue>, DeckError>;
}

#[derive(Debug)]
struct MockConnector {
    entries: BTreeMap<String, StateValue>,
}

impl Connector for MockConnector {
    fn initial(&self) -> StateSnapshot {
        StateSnapshot {
            stream: SOURCE.into(),
            seq: 0,
            entries: self.entries.clone(),
        }
    }

    fn invoke(
        &self,
        action: &ActionInvoke,
        state: &StateSnapshot,
    ) -> Result<BTreeMap<String, StateValue>, DeckError> {
        let key = action
            .params
            .get("key")
            .and_then(Value::as_str)
            .ok_or(DeckError::InvalidAction)?;
        if action.action != "toggle" || !self.entries.contains_key(key) {
            return Err(DeckError::InvalidAction);
        }
        if state.stream.as_str() != SOURCE {
            return Err(DeckError::Unavailable(key.into()));
        }
        let Some(StateValue::Known(Value::Bool(on))) = state.entries.get(key) else {
            return Err(DeckError::Unavailable(key.into()));
        };
        Ok(BTreeMap::from([(
            key.into(),
            StateValue::Known(Value::Bool(!on)),
        )]))
    }
}

#[cfg(test)]
mod tests;
