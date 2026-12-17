//! State streams: a snapshot on connect, then sequenced deltas.
//!
//! Sequence numbers are `u64` in Rust but travel as JSON numbers, so they must stay at or
//! below 2^53 to survive a JavaScript receiver.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ids::StreamId;
use crate::state::StateValue;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct StateSnapshot {
    pub stream: StreamId,
    pub seq: u64,
    /// Connector-relative key to value.
    pub entries: BTreeMap<String, StateValue>,
}

/// Changes since the previous message on the stream; `seq` is the previous `seq` plus one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct StateDelta {
    pub stream: StreamId,
    pub seq: u64,
    pub changes: BTreeMap<String, StateValue>,
}

/// What a receiver should do with an incoming delta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaVerdict {
    Apply,
    /// Already seen or superseded; drop it.
    Stale,
    /// Deltas were missed; request a fresh snapshot.
    Gap {
        expected: u64,
        got: u64,
    },
    /// No snapshot yet (or one is already owed after a gap); request one.
    AwaitingSnapshot,
}

impl DeltaVerdict {
    pub fn needs_snapshot(self) -> bool {
        matches!(self, Self::Gap { .. } | Self::AwaitingSnapshot)
    }
}

/// Receiver-side sequence bookkeeping for one stream.
///
/// After a gap the tracker refuses further deltas until [`on_snapshot`](Self::on_snapshot),
/// so a receiver asks for one snapshot rather than one per late delta.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SequenceTracker {
    last: Option<u64>,
}

impl SequenceTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_seq(&self) -> Option<u64> {
        self.last
    }

    pub fn on_snapshot(&mut self, seq: u64) {
        self.last = Some(seq);
    }

    pub fn on_delta(&mut self, seq: u64) -> DeltaVerdict {
        let Some(last) = self.last else {
            return DeltaVerdict::AwaitingSnapshot;
        };
        let expected = last.saturating_add(1);
        if seq <= last {
            DeltaVerdict::Stale
        } else if seq == expected {
            self.last = Some(seq);
            DeltaVerdict::Apply
        } else {
            self.last = None;
            DeltaVerdict::Gap { expected, got: seq }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn snapshot_distinguishes_unknown_from_false() {
        let snap = StateSnapshot {
            stream: "obs".into(),
            seq: 4,
            entries: BTreeMap::from([
                ("streaming".to_owned(), StateValue::Known(json!(false))),
                ("scene".to_owned(), StateValue::Unknown),
            ]),
        };
        assert_eq!(
            serde_json::to_value(&snap).unwrap(),
            json!({
                "stream": "obs",
                "seq": 4,
                "entries": {
                    "streaming": {"status": "known", "value": false},
                    "scene": {"status": "unknown"}
                }
            })
        );
    }

    #[test]
    fn delta_before_snapshot_demands_a_snapshot() {
        let mut t = SequenceTracker::new();
        let verdict = t.on_delta(1);
        assert_eq!(verdict, DeltaVerdict::AwaitingSnapshot);
        assert!(verdict.needs_snapshot());
        assert_eq!(t.last_seq(), None);
    }

    #[test]
    fn consecutive_deltas_apply() {
        let mut t = SequenceTracker::new();
        t.on_snapshot(10);
        assert_eq!(t.on_delta(11), DeltaVerdict::Apply);
        assert_eq!(t.on_delta(12), DeltaVerdict::Apply);
        assert_eq!(t.last_seq(), Some(12));
    }

    #[test]
    fn duplicate_and_old_deltas_are_stale_and_do_not_move_the_tracker() {
        let mut t = SequenceTracker::new();
        t.on_snapshot(5);
        assert_eq!(t.on_delta(6), DeltaVerdict::Apply);
        assert_eq!(t.on_delta(6), DeltaVerdict::Stale);
        assert_eq!(t.on_delta(5), DeltaVerdict::Stale);
        assert_eq!(t.on_delta(0), DeltaVerdict::Stale);
        assert!(!DeltaVerdict::Stale.needs_snapshot());
        assert_eq!(t.last_seq(), Some(6));
        assert_eq!(t.on_delta(7), DeltaVerdict::Apply);
    }

    #[test]
    fn skipped_delta_reports_gap_with_expected_and_got() {
        let mut t = SequenceTracker::new();
        t.on_snapshot(1);
        let verdict = t.on_delta(3);
        assert_eq!(
            verdict,
            DeltaVerdict::Gap {
                expected: 2,
                got: 3
            }
        );
        assert!(verdict.needs_snapshot());
    }

    #[test]
    fn out_of_order_delta_after_gap_does_not_apply_until_resync() {
        let mut t = SequenceTracker::new();
        t.on_snapshot(1);
        assert_eq!(
            t.on_delta(3),
            DeltaVerdict::Gap {
                expected: 2,
                got: 3
            }
        );
        assert_eq!(t.on_delta(2), DeltaVerdict::AwaitingSnapshot);
        assert_eq!(t.on_delta(4), DeltaVerdict::AwaitingSnapshot);
    }

    #[test]
    fn snapshot_after_gap_resyncs_and_resumes_applying() {
        let mut t = SequenceTracker::new();
        t.on_snapshot(1);
        assert!(t.on_delta(5).needs_snapshot());
        t.on_snapshot(6);
        assert_eq!(t.on_delta(5), DeltaVerdict::Stale);
        assert_eq!(t.on_delta(7), DeltaVerdict::Apply);
    }

    #[test]
    fn snapshot_resets_to_its_own_sequence_even_if_lower() {
        let mut t = SequenceTracker::new();
        t.on_snapshot(100);
        t.on_snapshot(3);
        assert_eq!(t.on_delta(4), DeltaVerdict::Apply);
    }

    #[test]
    fn max_sequence_does_not_overflow() {
        let mut t = SequenceTracker::new();
        t.on_snapshot(u64::MAX);
        assert_eq!(t.on_delta(u64::MAX), DeltaVerdict::Stale);
    }
}
