//! Raw input from surfaces. The hub derives taps, long-presses and double-taps from these.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ids::{ControlId, SurfaceId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct InputEvent {
    pub surface: SurfaceId,
    pub control: ControlId,
    pub event: InputKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputKind {
    Down,
    Up,
    /// Relative rotation in detents; negative is counter-clockwise.
    Turn {
        delta: i32,
    },
    /// Absolute position of a fader or touch strip, normalised to `0.0..=1.0`.
    Value {
        v: f64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn input_kinds_wire_shapes() {
        let cases = [
            (InputKind::Down, json!({"type": "down"})),
            (InputKind::Up, json!({"type": "up"})),
            (
                InputKind::Turn { delta: -2 },
                json!({"type": "turn", "delta": -2}),
            ),
            (
                InputKind::Value { v: 0.5 },
                json!({"type": "value", "v": 0.5}),
            ),
        ];
        for (kind, wire) in cases {
            assert_eq!(serde_json::to_value(kind).unwrap(), wire);
            assert_eq!(serde_json::from_value::<InputKind>(wire).unwrap(), kind);
        }
    }

    #[test]
    fn event_nests_the_kind_under_event() {
        let ev = InputEvent {
            surface: "s".into(),
            control: "c".into(),
            event: InputKind::Down,
        };
        assert_eq!(
            serde_json::to_value(&ev).unwrap(),
            json!({"surface": "s", "control": "c", "event": {"type": "down"}})
        );
    }

    #[test]
    fn unknown_input_type_is_rejected() {
        assert!(serde_json::from_value::<InputKind>(json!({"type": "hold"})).is_err());
    }
}
