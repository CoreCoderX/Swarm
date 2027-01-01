#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_search::fuzzing::{parse_torrents_csv_search, release_invariants_hold};

fuzz_target!(|data: &[u8]| {
    let limit = data
        .get(..4)
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map_or(200, u32::from_le_bytes);
    let body = data.get(4..).unwrap_or_default();
    if let Ok(releases) = parse_torrents_csv_search(body, limit) {
        let bounded_limit = usize::try_from(limit.clamp(1, 200)).unwrap_or(usize::MAX);
        assert!(releases.len() <= bounded_limit);
        for release in &releases {
            assert!(
                release_invariants_hold(release),
                "Torrents-CSV release invariant violated: {release:?}"
            );
        }
    }
});
