#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_search::fuzzing::{parse_internet_archive_search, release_invariants_hold};

fuzz_target!(|data: &[u8]| {
    let rows = data
        .get(..4)
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map_or(50, u32::from_le_bytes);
    let body = data.get(4..).unwrap_or_default();
    if let Ok(releases) = parse_internet_archive_search(body, rows) {
        let bounded_rows = usize::try_from(rows.clamp(1, 50)).unwrap_or(usize::MAX);
        assert!(releases.len() <= bounded_rows);
        let mut seen = Vec::new();
        for release in &releases {
            assert!(
                release_invariants_hold(release),
                "Internet Archive release invariant violated: {release:?}"
            );
            assert!(
                seen.iter().all(|id| id != &release.result_id),
                "duplicate Internet Archive result id: {}",
                release.result_id
            );
            seen.push(release.result_id.clone());
        }
    }
});
