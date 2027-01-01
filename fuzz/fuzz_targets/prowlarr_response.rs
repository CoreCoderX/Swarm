#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_search::fuzzing::{parse_prowlarr_search, release_invariants_hold};

fuzz_target!(|data: &[u8]| {
    if let Ok(releases) = parse_prowlarr_search(data) {
        for release in &releases {
            assert!(
                release_invariants_hold(release),
                "Prowlarr release invariant violated: {release:?}"
            );
        }
    }
});
