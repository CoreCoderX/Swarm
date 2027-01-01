#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_search::fuzzing::{parse_torznab_search, release_invariants_hold};

fuzz_target!(|data: &[u8]| {
    let limit = data
        .get(..4)
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map_or(100, u32::from_le_bytes);
    let body = data.get(4..).unwrap_or_default();
    if let Ok(releases) = parse_torznab_search(body, limit) {
        let bounded_limit = usize::try_from(limit.clamp(1, 100)).unwrap_or(usize::MAX);
        assert!(releases.len() <= bounded_limit);
        for release in &releases {
            assert!(
                release_invariants_hold(release),
                "Torznab release invariant violated: {release:?}"
            );
        }
    }
});
