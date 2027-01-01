//! Pure parser entry points exposed for the out-of-tree fuzzing workspace.
//!
//! Compiled only with the non-default `fuzzing` feature.

use crate::server::{ByteRange, parse_range};

/// Outcome of parsing an HTTP `Range` request header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedHttpRange {
    /// No header was present: the whole entity is served with `200`.
    Full,
    /// A satisfiable inclusive byte range (both bounds below the entity length).
    Partial {
        /// First byte position.
        start: u64,
        /// Last byte position, inclusive.
        end: u64,
    },
}

/// Parses an optional `Range` header against an entity of `len` bytes.
///
/// Mirrors the loopback stream server's decision: `None` means the header is
/// malformed, multi-range, or unsatisfiable and the server responds `416`.
pub fn parse_http_range(header: Option<&str>, len: u64) -> Option<ParsedHttpRange> {
    match parse_range(header, len)? {
        ByteRange::Full => Some(ParsedHttpRange::Full),
        ByteRange::Partial { start, end } => Some(ParsedHttpRange::Partial { start, end }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_and_partial_ranges_obey_invariants() {
        assert_eq!(parse_http_range(None, 0), Some(ParsedHttpRange::Full));
        assert_eq!(parse_http_range(None, 10), Some(ParsedHttpRange::Full));
        assert_eq!(
            parse_http_range(Some("bytes=0-9"), 10),
            Some(ParsedHttpRange::Partial { start: 0, end: 9 })
        );
        assert_eq!(
            parse_http_range(Some("bytes=-4"), 10),
            Some(ParsedHttpRange::Partial { start: 6, end: 9 })
        );
        assert_eq!(
            parse_http_range(Some("bytes=5-"), 10),
            Some(ParsedHttpRange::Partial { start: 5, end: 9 })
        );
    }

    #[test]
    fn malformed_unsatisfiable_or_empty_entity_ranges_return_none() {
        assert_eq!(parse_http_range(Some("bytes=0-0"), 0), None);
        assert_eq!(parse_http_range(Some("bytes=5-2"), 10), None);
        assert_eq!(parse_http_range(Some("bytes=10-12"), 10), None);
        assert_eq!(parse_http_range(Some("bytes=0-1, 4-5"), 10), None);
        assert_eq!(parse_http_range(Some("items=0-1"), 10), None);
        assert_eq!(parse_http_range(Some("bytes=abc-def"), 10), None);
        assert_eq!(parse_http_range(Some(""), 10), None);
    }
}
