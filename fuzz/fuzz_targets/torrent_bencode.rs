#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_domain::InfoHash;
use swarm_search::fuzzing::validate_torrent_bytes;

fuzz_target!(|data: &[u8]| {
    let (expected, torrent) = match data
        .get(..20)
        .and_then(|head| <[u8; 20]>::try_from(head).ok())
    {
        Some(head) => (
            Some(InfoHash::from_bytes(head)),
            data.get(20..).unwrap_or_default(),
        ),
        None => (None, data),
    };

    let baseline = validate_torrent_bytes(torrent, None);
    if let Some(validated) = &baseline {
        assert_eq!(validated.bytes.as_ref(), torrent);
        assert!(validate_torrent_bytes(torrent, Some(validated.info_hash)).is_some());
        if let Some(expected) = expected {
            if expected == validated.info_hash {
                let matched = validate_torrent_bytes(torrent, Some(expected))
                    .expect("matching expected hash must validate");
                assert_eq!(matched.info_hash, expected);
            } else {
                assert!(validate_torrent_bytes(torrent, Some(expected)).is_none());
            }
        }
    } else if let Some(expected) = expected {
        assert!(validate_torrent_bytes(torrent, Some(expected)).is_none());
    }

    if let Some(validated) = validate_torrent_bytes(torrent, expected) {
        assert_eq!(validated.bytes.as_ref(), torrent);
        assert!(expected.is_none_or(|hash| hash == validated.info_hash));
    }
});
