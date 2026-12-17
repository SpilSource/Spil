//! Action invocation and its lifecycle.
//!
//! Delivery is at-most-once: the hub never retries an invocation, and a lost invocation is
//! reported to surfaces as `failed`, not replayed.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::ids::string_id;

string_id!(
    /// Unique per invocation; chosen by whoever starts the action.
    InvocationId
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ActionInvoke {
    pub invocation: InvocationId,
    /// Action id as declared by the target's capabilities.
    pub action: String,
    pub params: Value,
}

/// Immediate response to `action.invoke`; progress follows as [`ActionLifecycle`] notifications.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ActionAck {
    pub invocation: InvocationId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActionPhase {
    Accepted,
    Running,
    Done,
    Failed { reason: String },
}

impl ActionPhase {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Done | Self::Failed { .. })
    }

    /// `accepted → running → done | failed`, with `accepted → done | failed` also allowed for
    /// actions that finish before reporting progress. Terminal phases are final.
    pub fn can_transition_to(&self, next: &Self) -> bool {
        match self {
            Self::Accepted => matches!(next, Self::Running | Self::Done | Self::Failed { .. }),
            Self::Running => next.is_terminal(),
            Self::Done | Self::Failed { .. } => false,
        }
    }
}

/// Broadcast to every surface subscribed to the action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
pub struct ActionLifecycle {
    pub invocation: InvocationId,
    pub phase: ActionPhase,
    /// Hub timestamp in milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub at_ms: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn failed() -> ActionPhase {
        ActionPhase::Failed {
            reason: "boom".into(),
        }
    }

    #[test]
    fn allowed_transitions() {
        use ActionPhase::*;
        assert!(Accepted.can_transition_to(&Running));
        assert!(Accepted.can_transition_to(&Done));
        assert!(Accepted.can_transition_to(&failed()));
        assert!(Running.can_transition_to(&Done));
        assert!(Running.can_transition_to(&failed()));
    }

    #[test]
    fn disallowed_transitions() {
        use ActionPhase::*;
        assert!(!Accepted.can_transition_to(&Accepted));
        assert!(!Running.can_transition_to(&Running));
        assert!(!Running.can_transition_to(&Accepted));
    }

    #[test]
    fn nothing_leaves_a_terminal_phase() {
        use ActionPhase::*;
        for terminal in [Done, failed()] {
            for next in [Accepted, Running, Done, failed()] {
                assert!(
                    !terminal.can_transition_to(&next),
                    "{terminal:?} -> {next:?}"
                );
            }
        }
    }

    #[test]
    fn lifecycle_wire_shape() {
        let ev = ActionLifecycle {
            invocation: InvocationId::new("inv-1"),
            phase: failed(),
            at_ms: Some(1_700_000_000_000),
        };
        assert_eq!(
            serde_json::to_value(&ev).unwrap(),
            json!({
                "invocation": "inv-1",
                "phase": {"type": "failed", "reason": "boom"},
                "at_ms": 1_700_000_000_000_u64
            })
        );
        let running: ActionLifecycle =
            serde_json::from_value(json!({"invocation": "i", "phase": {"type": "running"}}))
                .unwrap();
        assert_eq!(running.phase, ActionPhase::Running);
        assert_eq!(running.at_ms, None);
    }

    #[test]
    fn invoke_wire_shape() {
        let invoke = ActionInvoke {
            invocation: "inv-2".into(),
            action: "obs.scene.switch".into(),
            params: json!({"scene": "Gaming"}),
        };
        assert_eq!(
            serde_json::to_value(&invoke).unwrap(),
            json!({"invocation": "inv-2", "action": "obs.scene.switch", "params": {"scene": "Gaming"}})
        );
    }
}
