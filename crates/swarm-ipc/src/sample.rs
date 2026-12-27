//! Sample request/response/stream DTOs used by the IPC round-trip command.
//!
//! The sample is a small deterministic state machine that exercises every part
//! of the contract: a validated request, an error envelope for invalid input,
//! a snapshot followed by a delta on a typed channel, and a response that
//! reports the two envelope sequence numbers. It stays in the shell as a
//! diagnostic self-test for the IPC plumbing.

use serde::{Deserialize, Serialize};

use crate::error::{AppError, CODE_INVALID_REQUEST, MESSAGE_INVALID_REQUEST};
use crate::{EventEnvelope, IPC_PROTOCOL_VERSION};

/// Maximum number of Unicode scalar values accepted in [`SampleRequest::label`].
pub const SAMPLE_MAX_LABEL_CHARS: usize = 64;

/// Largest accepted [`SampleRequest::increment`].
pub const SAMPLE_MAX_INCREMENT: u32 = 1000;

/// Envelope sequence number of the initial snapshot.
pub const SAMPLE_SNAPSHOT_SEQ: u64 = 1;

/// Envelope sequence number of the delta that follows the snapshot.
pub const SAMPLE_DELTA_SEQ: u64 = 2;

/// Input to the sample round-trip command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SampleRequest {
    /// Short label echoed in the snapshot and the response.
    pub label: String,
    /// Amount added by the delta; must be in `1..=1000`.
    pub increment: u32,
}

impl SampleRequest {
    /// Validates the request, returning an [`AppError`] envelope on failure.
    ///
    /// # Errors
    ///
    /// Returns `invalid_request` with `details.field` set to `label` or
    /// `increment` and `details.rule` naming the failed rule.
    pub fn validate(&self) -> Result<(), AppError> {
        let invalid = |field: &str, rule: &str| {
            AppError::new(CODE_INVALID_REQUEST, MESSAGE_INVALID_REQUEST)
                .with_detail("field", field)
                .with_detail("rule", rule)
        };
        if self.label.trim().is_empty() {
            return Err(invalid("label", "empty"));
        }
        if self.label.chars().count() > SAMPLE_MAX_LABEL_CHARS {
            return Err(invalid("label", "too_long")
                .with_detail("limit", SAMPLE_MAX_LABEL_CHARS.to_string()));
        }
        if self.label.chars().any(char::is_control) {
            return Err(invalid("label", "control_character"));
        }
        if self.increment == 0 || self.increment > SAMPLE_MAX_INCREMENT {
            return Err(invalid("increment", "out_of_range")
                .with_detail("min", "1")
                .with_detail("max", SAMPLE_MAX_INCREMENT.to_string()));
        }
        Ok(())
    }
}

/// Full state sent as the first message of the sample stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SampleSnapshot {
    /// Echoed request label.
    pub label: String,
    /// Counter before any delta is applied (always 0).
    pub counter: u32,
}

/// Incremental change sent after the snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SampleDelta {
    /// Amount to add to [`SampleSnapshot::counter`].
    pub counter_delta: u32,
}

/// Payload of an [`EventEnvelope`] on the sample channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SampleStreamEvent {
    /// First message on the channel; replaces any existing projection.
    Snapshot {
        /// Complete projection state.
        snapshot: SampleSnapshot,
    },
    /// Subsequent message; applies on top of the snapshot when `seq` is contiguous.
    Delta {
        /// Incremental change to apply.
        delta: SampleDelta,
    },
}

/// Response returned by the sample round-trip command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SampleResponse {
    /// Echoed request label.
    pub label: String,
    /// Projected counter after snapshot plus delta (equal to the increment).
    pub counter: u32,
    /// Sequence number of the snapshot envelope sent on the channel.
    #[specta(type = specta_typescript::Number)]
    pub snapshot_seq: u64,
    /// Sequence number of the delta envelope sent on the channel.
    #[specta(type = specta_typescript::Number)]
    pub delta_seq: u64,
}

/// Validates a sample request and builds the envelopes and response it produces.
///
/// The shell sends the two envelopes in order on the command's channel and
/// returns the response. Keeping the pure part here lets tests in both Rust
/// and TypeScript share the same expectations.
///
/// # Errors
///
/// Returns the same [`AppError`] as [`SampleRequest::validate`].
pub fn sample_roundtrip(
    request: &SampleRequest,
    emitted_at_ms: u64,
) -> Result<(SampleResponse, [EventEnvelope<SampleStreamEvent>; 2]), AppError> {
    request.validate()?;
    let snapshot = EventEnvelope::new(
        SAMPLE_SNAPSHOT_SEQ,
        emitted_at_ms,
        SampleStreamEvent::Snapshot {
            snapshot: SampleSnapshot {
                label: request.label.clone(),
                counter: 0,
            },
        },
    );
    let delta = EventEnvelope::new(
        SAMPLE_DELTA_SEQ,
        emitted_at_ms,
        SampleStreamEvent::Delta {
            delta: SampleDelta {
                counter_delta: request.increment,
            },
        },
    );
    let response = SampleResponse {
        label: request.label.clone(),
        counter: request.increment,
        snapshot_seq: SAMPLE_SNAPSHOT_SEQ,
        delta_seq: SAMPLE_DELTA_SEQ,
    };
    debug_assert_eq!(snapshot.protocol_version, IPC_PROTOCOL_VERSION);
    Ok((response, [snapshot, delta]))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        SAMPLE_DELTA_SEQ, SAMPLE_MAX_INCREMENT, SAMPLE_MAX_LABEL_CHARS, SAMPLE_SNAPSHOT_SEQ,
        SampleRequest, sample_roundtrip,
    };
    use crate::IPC_PROTOCOL_VERSION;

    fn request(label: &str, increment: u32) -> SampleRequest {
        SampleRequest {
            label: label.to_owned(),
            increment,
        }
    }

    #[test]
    fn valid_request_produces_snapshot_then_delta() {
        let (response, envelopes) =
            sample_roundtrip(&request("swarm", 7), 1_798_425_600_000).expect("request is valid");
        assert_eq!(response.label, "swarm");
        assert_eq!(response.counter, 7);
        assert_eq!(response.snapshot_seq, SAMPLE_SNAPSHOT_SEQ);
        assert_eq!(response.delta_seq, SAMPLE_DELTA_SEQ);
        assert_eq!(envelopes.len(), 2);
        assert_eq!(envelopes[0].seq, SAMPLE_SNAPSHOT_SEQ);
        assert_eq!(envelopes[1].seq, SAMPLE_DELTA_SEQ);
        assert_eq!(envelopes[0].protocol_version, IPC_PROTOCOL_VERSION);
        assert_eq!(envelopes[0].emitted_at_ms, 1_798_425_600_000);
        assert_eq!(envelopes[1].emitted_at_ms, 1_798_425_600_000);
        let snapshot = serde_json::to_value(&envelopes[0]).expect("snapshot serializes");
        let delta = serde_json::to_value(&envelopes[1]).expect("delta serializes");
        assert_eq!(
            snapshot,
            json!({
                "protocolVersion": 1,
                "seq": 1,
                "emittedAtMs": 1_798_425_600_000u64,
                "payload": {
                    "type": "snapshot",
                    "snapshot": { "label": "swarm", "counter": 0 }
                }
            })
        );
        assert_eq!(
            delta,
            json!({
                "protocolVersion": 1,
                "seq": 2,
                "emittedAtMs": 1_798_425_600_000u64,
                "payload": {
                    "type": "delta",
                    "delta": { "counterDelta": 7 }
                }
            })
        );
    }

    #[test]
    fn error_envelopes_use_the_contract_keys() {
        let error = sample_roundtrip(&request("swarm", 0), 0).expect_err("zero increment");
        let value = serde_json::to_value(&error).expect("error serializes");
        assert_eq!(value.get("code"), Some(&json!("invalid_request")));
        assert_eq!(
            value.get("message_key"),
            Some(&json!("error.ipc.invalid_request"))
        );
        assert_eq!(
            value.get("details"),
            Some(
                &json!({ "field": "increment", "rule": "out_of_range", "min": "1", "max": "1000" })
            )
        );
    }

    #[test]
    fn rejects_blank_label() {
        let error = sample_roundtrip(&request("   ", 1), 0).expect_err("blank label is invalid");
        assert_eq!(error.code, crate::CODE_INVALID_REQUEST);
        assert_eq!(error.message_key, crate::MESSAGE_INVALID_REQUEST);
        assert_eq!(
            error.details.get("field").map(String::as_str),
            Some("label")
        );
        assert_eq!(error.details.get("rule").map(String::as_str), Some("empty"));
    }

    #[test]
    fn rejects_overlong_label_at_the_character_boundary() {
        let at_limit = "a".repeat(SAMPLE_MAX_LABEL_CHARS);
        assert!(sample_roundtrip(&request(&at_limit, 1), 0).is_ok());
        let over_limit = "a".repeat(SAMPLE_MAX_LABEL_CHARS + 1);
        let error = sample_roundtrip(&request(&over_limit, 1), 0).expect_err("too long");
        assert_eq!(
            error.details.get("rule").map(String::as_str),
            Some("too_long")
        );
        assert_eq!(error.details.get("limit").map(String::as_str), Some("64"));
    }

    #[test]
    fn rejects_control_characters_in_label() {
        let error = sample_roundtrip(&request("bad\nlabel", 1), 0).expect_err("control char");
        assert_eq!(
            error.details.get("rule").map(String::as_str),
            Some("control_character")
        );
    }

    #[test]
    fn rejects_increment_outside_the_allowed_range() {
        let zero = sample_roundtrip(&request("swarm", 0), 0).expect_err("zero is invalid");
        assert_eq!(
            zero.details.get("field").map(String::as_str),
            Some("increment")
        );
        assert_eq!(
            zero.details.get("rule").map(String::as_str),
            Some("out_of_range")
        );
        assert_eq!(zero.details.get("min").map(String::as_str), Some("1"));
        let max = SAMPLE_MAX_INCREMENT.to_string();
        assert_eq!(
            zero.details.get("max").map(String::as_str),
            Some(max.as_str())
        );
        assert!(sample_roundtrip(&request("swarm", SAMPLE_MAX_INCREMENT), 0).is_ok());
        let high = sample_roundtrip(&request("swarm", SAMPLE_MAX_INCREMENT + 1), 0)
            .expect_err("above max is invalid");
        assert_eq!(high.code, "invalid_request");
    }
}
