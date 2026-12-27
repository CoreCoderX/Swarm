//! Event envelope carried by every streamed channel message.

use serde::{Deserialize, Serialize};

use crate::IPC_PROTOCOL_VERSION;

/// Envelope around every message sent from Rust to the UI over a Tauri
/// `Channel`.
///
/// Wire shape (camelCase JSON):
///
/// ```json
/// {
///   "protocolVersion": 1,
///   "seq": 1,
///   "emittedAtMs": 1798425600000,
///   "payload": { "type": "snapshot", "snapshot": { "label": "a", "counter": 0 } }
/// }
/// ```
///
/// * `protocol_version` must equal [`IPC_PROTOCOL_VERSION`]; a mismatch is a
///   breaking wire change and the UI must fail closed instead of interpreting
///   the payload.
/// * `seq` starts at 1 and increases by exactly one per message on a channel.
///   The first message is always a snapshot with `seq == 1`; gaps mark the
///   projection stale until a new snapshot arrives.
/// * `emitted_at_ms` is Unix epoch milliseconds (UTC) when the envelope was
///   produced. It is informational; ordering is defined by `seq`.
/// * `payload` is a domain event enum tagged with `"type"` (for example
///   `SampleStreamEvent` with `snapshot`/`delta` variants).
///
/// `seq` and `emitted_at_ms` are `u64` in Rust and `number` in TypeScript.
/// Sequence numbers stay far below 2^53; epoch milliseconds remain exact until
/// the year 287,396, so the JavaScript safe-integer limit is not a concern for
/// these two fields. Any field that can exceed 2^53 (hashes, byte offsets of
/// huge files) must use a string on the wire instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: Deserialize<'de>"))]
pub struct EventEnvelope<T> {
    /// Wire protocol version; must equal [`IPC_PROTOCOL_VERSION`].
    pub protocol_version: u32,
    /// Strictly increasing per-channel sequence number starting at 1.
    #[specta(type = specta_typescript::Number)]
    pub seq: u64,
    /// Unix epoch milliseconds when the envelope was produced.
    #[specta(type = specta_typescript::Number)]
    pub emitted_at_ms: u64,
    /// Domain event payload, normally a `#[serde(tag = "type")]` enum.
    pub payload: T,
}

impl<T> EventEnvelope<T> {
    /// Wraps a payload in an envelope tagged with [`IPC_PROTOCOL_VERSION`].
    #[must_use]
    pub fn new(seq: u64, emitted_at_ms: u64, payload: T) -> Self {
        Self {
            protocol_version: IPC_PROTOCOL_VERSION,
            seq,
            emitted_at_ms,
            payload,
        }
    }
}
