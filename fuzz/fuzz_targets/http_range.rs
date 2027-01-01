#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_stream::fuzzing::{ParsedHttpRange, parse_http_range};

fn check(parsed: Option<ParsedHttpRange>, header_present: bool, len: u64) {
    match parsed {
        Some(ParsedHttpRange::Full) => {
            assert!(!header_present);
        }
        Some(ParsedHttpRange::Partial { start, end }) => {
            assert!(header_present);
            assert!(len > 0);
            assert!(start <= end);
            assert!(end < len);
        }
        None => {
            assert!(header_present || len == 0);
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let len = data
        .get(..8)
        .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
        .map_or(0, u64::from_le_bytes);
    let header = std::str::from_utf8(data).ok();
    check(parse_http_range(header, len), header.is_some(), len);

    let lossy_string = String::from_utf8_lossy(data);
    let lossy: &str = lossy_string.as_ref();
    for candidate_len in [0_u64, 1, 9, 100, len, u64::MAX] {
        let parsed = parse_http_range(Some(lossy), candidate_len);
        check(parsed, true, candidate_len);
        if candidate_len == 0 {
            assert_eq!(parsed, None);
        }
    }
    assert_eq!(parse_http_range(None, len), Some(ParsedHttpRange::Full));
});
