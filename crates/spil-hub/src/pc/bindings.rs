use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};
use spil_protocol::render::{Activity, Tone};
use spil_protocol::{
    ActionInvoke, ControlContent, InvocationId, RichButton, StateSnapshot, StateValue,
};

use super::PcError;

#[derive(Default, Deserialize)]
#[serde(transparent)]
pub struct PcBindings([Option<Shortcut>; 4]);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shortcut {
    label: String,
    action: String,
    params: Value,
}

impl fmt::Debug for PcBindings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PcBindings").finish_non_exhaustive()
    }
}

pub(super) fn known<'a>(state: &'a StateSnapshot, key: &str) -> Option<&'a Value> {
    match state.entries.get(key)? {
        StateValue::Known(value) => Some(value),
        StateValue::Unknown => None,
    }
}

const KEYS: [(&str, &str, &str); 12] = [
    ("Play / pause", "play", "media.play_pause"),
    ("Previous", "skip-back", "media.previous"),
    ("Next", "skip-forward", "media.next"),
    ("Stop", "stop", "media.stop"),
    ("Quieter", "volume-down", "volume.set"),
    ("Louder", "volume-up", "volume.set"),
    ("Mute", "mute", "volume.mute"),
    ("Focused app", "focus", "volume.app_mute"),
    ("Shortcut 1", "terminal", ""),
    ("Shortcut 2", "keyboard", ""),
    ("Shortcut 3", "text", ""),
    ("Shortcut 4", "sliders", ""),
];

#[cfg(test)]
mod tests;

impl PcBindings {
    pub fn parse(bytes: &[u8]) -> Result<Self, PcError> {
        if bytes.len() > 16384 {
            return Err(PcError::Bindings);
        }
        let bindings: Self = serde_json::from_slice(bytes).map_err(|_| PcError::Bindings)?;
        for key in bindings.0.iter().flatten() {
            if key.label.trim().is_empty()
                || key.label.len() > 64
                || !key.params.is_object()
                || !matches!(
                    key.action.as_str(),
                    "shell.run"
                        | "input.chord"
                        | "input.text"
                        | "volume.app_set"
                        | "volume.app_mute"
                        | "volume.set"
                        | "volume.mute"
                )
            {
                return Err(PcError::Bindings);
            }
        }
        Ok(bindings)
    }

    fn shortcut(&self, index: usize) -> Option<&Shortcut> {
        self.0.get(index.checked_sub(8)?)?.as_ref()
    }

    fn target<'a>(&'a self, index: usize, state: &StateSnapshot) -> Option<&'a str> {
        let action = self
            .shortcut(index)
            .map_or(KEYS.get(index)?.2, |key| &key.action);
        if !known(state, "actions")?
            .as_array()?
            .iter()
            .any(|id| id == action)
        {
            return None;
        }
        match index {
            4 | 5 => {
                known(state, "volume")?.as_f64()?;
            }
            6 => {
                known(state, "muted")?.as_bool()?;
            }
            7 => {
                known(state, "focused_app")?
                    .as_str()
                    .filter(|s| !s.trim().is_empty())?;
            }
            8.. => {
                self.shortcut(index)?;
            }
            _ => {}
        }
        Some(action)
    }

    pub(super) fn action(
        &self,
        index: usize,
        state: &StateSnapshot,
        invocation: InvocationId,
    ) -> Option<ActionInvoke> {
        let action = self.target(index, state)?.to_owned();
        let params = match index {
            4 | 5 => {
                let level = known(state, "volume")?.as_f64()?;
                let step = if index == 4 { -0.05 } else { 0.05 };
                json!({"level": (level + step).clamp(0.0,1.0)})
            }
            6 => json!({"muted": !known(state, "muted")?.as_bool()?}),
            7 => json!({"app":known(state,"focused_app")?,"muted":true}),
            8.. => self.shortcut(index)?.params.clone(),
            _ => json!({}),
        };
        Some(ActionInvoke {
            invocation,
            action,
            params,
        })
    }

    pub(crate) fn render(
        &self,
        index: usize,
        state: &StateSnapshot,
        activity: Activity,
    ) -> ControlContent {
        let Some(&(title, icon, _)) = KEYS.get(index) else {
            return ControlContent::Clear;
        };
        let label = match index {
            4 | 5 => known(state, "volume").and_then(Value::as_f64).map_or_else(
                || title.to_owned(),
                |v| format!("{title} · {:.0}%", v * 100.0),
            ),
            7 => known(state, "focused_app")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map_or_else(
                    || title.to_owned(),
                    |name| format!("Mute {}", name.chars().take(32).collect::<String>()),
                ),
            _ => self
                .shortcut(index)
                .map_or_else(|| title.into(), |key| key.label.clone()),
        };
        let active = index == 6 && known(state, "muted").and_then(Value::as_bool) == Some(true);
        ControlContent::Rich(RichButton {
            label,
            icon: Some(icon.to_owned()),
            active,
            activity,
            available: self.target(index, state).is_some(),
            tone: if active { Tone::Warning } else { Tone::Neutral },
        })
    }
}
