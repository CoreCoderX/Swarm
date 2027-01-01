#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_domain::{MAX_MAGNET_BYTES, MAX_MAGNET_TRACKERS, MagnetLink};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(link) = MagnetLink::parse(text) else {
        return;
    };
    assert!(link.trackers().len() <= MAX_MAGNET_TRACKERS);
    assert_eq!(link.info_hash().to_hex().len(), 40);
    if let Some(name) = link.display_name() {
        assert!(!name.is_empty());
        assert!(!name.chars().any(char::is_control));
    }
    for tracker in link.trackers() {
        assert!(!tracker.is_empty());
        let lower = tracker.to_ascii_lowercase();
        assert!(
            lower.starts_with("http://")
                || lower.starts_with("https://")
                || lower.starts_with("udp://")
        );
    }
    let canonical = link.to_uri();
    assert!(canonical.starts_with("magnet:?xt=urn%3Abtih%3A"));
    // Percent-encoding can expand long tracker lists past the input cap, so
    // only assert reparse stability while the canonical URI fits the cap.
    if canonical.len() <= MAX_MAGNET_BYTES {
        let reparsed = MagnetLink::parse(&canonical).expect("canonical magnet must reparse");
        assert_eq!(reparsed, link);
    }
});
