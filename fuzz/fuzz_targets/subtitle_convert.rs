#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_stream::{SubtitleFormat, convert_to_vtt};

fuzz_target!(|data: &[u8]| {
    for format in [SubtitleFormat::Srt, SubtitleFormat::Vtt, SubtitleFormat::Ass] {
        if let Ok(vtt) = convert_to_vtt(format, data) {
            assert!(vtt.starts_with("WEBVTT"));
            assert!(!vtt.contains('\0'));
            assert!(vtt.len() <= swarm_stream::MAX_SUBTITLE_OUTPUT_BYTES);
        }
    }
});
