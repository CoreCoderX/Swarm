//! Pure playlist ordering, resume, and watched rules.
//!
//! These functions are deterministic and side-effect free so they can be unit
//! tested and reused by the core actor without touching the store or engine.

use std::cmp::Ordering;
use std::path::Path;

use swarm_domain::{FileIndex, InfoHash};

/// Fraction of a known duration at which a file counts as watched (`90%`).
pub const WATCHED_PERCENT: u64 = 90;

/// One playable file entry in a torrent's playback playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaCandidate {
    /// Torrent that owns the file.
    pub info_hash: InfoHash,
    /// Zero-based file index in torrent metadata order.
    pub file_index: FileIndex,
    /// Relative path (torrent metadata order) used for natural sorting.
    pub path: String,
    /// Display title (usually the file name).
    pub title: String,
    /// File length in bytes.
    pub length_bytes: u64,
}

/// One ordered playlist entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackEntry {
    /// Torrent that owns the file.
    pub info_hash: InfoHash,
    /// Zero-based file index in torrent metadata order.
    pub file_index: FileIndex,
    /// Display title.
    pub title: String,
    /// Relative path inside the torrent.
    pub path: String,
    /// File length in bytes.
    pub length_bytes: u64,
}

/// Returns whether a file path has a media extension Swarm can offer to play.
#[must_use]
pub fn is_playable_media(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "mp4"
            | "m4v"
            | "mov"
            | "mkv"
            | "webm"
            | "avi"
            | "ogv"
            | "mp3"
            | "m4a"
            | "flac"
            | "ogg"
            | "oga"
            | "opus"
            | "wav"
    )
}

/// Natural, case-insensitive comparison: digit runs compare numerically and
/// text runs compare by lowercase code points with a case-sensitive tie break.
#[must_use]
pub fn natural_cmp(left: &str, right: &str) -> Ordering {
    let left_chars: Vec<char> = left.chars().collect();
    let right_chars: Vec<char> = right.chars().collect();
    let mut li = 0_usize;
    let mut ri = 0_usize;
    while li < left_chars.len() && ri < right_chars.len() {
        let lc = left_chars.get(li).copied().unwrap_or_default();
        let rc = right_chars.get(ri).copied().unwrap_or_default();
        if lc.is_ascii_digit() && rc.is_ascii_digit() {
            let l_start = li;
            let r_start = ri;
            while li < left_chars.len() && left_chars.get(li).is_some_and(char::is_ascii_digit) {
                li += 1;
            }
            while ri < right_chars.len() && right_chars.get(ri).is_some_and(char::is_ascii_digit) {
                ri += 1;
            }
            let l_digits = &left_chars.get(l_start..li).unwrap_or_default();
            let r_digits = &right_chars.get(r_start..ri).unwrap_or_default();
            let l_trimmed = l_digits
                .iter()
                .position(|c| *c != '0')
                .map_or(l_digits.get(l_digits.len().saturating_sub(1)..), |pos| {
                    l_digits.get(pos..)
                })
                .unwrap_or_default();
            let r_trimmed = r_digits
                .iter()
                .position(|c| *c != '0')
                .map_or(r_digits.get(r_digits.len().saturating_sub(1)..), |pos| {
                    r_digits.get(pos..)
                })
                .unwrap_or_default();
            let by_length = l_trimmed.len().cmp(&r_trimmed.len());
            if by_length != Ordering::Equal {
                return by_length;
            }
            for (ld, rd) in l_trimmed.iter().zip(r_trimmed.iter()) {
                let ord = ld.cmp(rd);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            // Leading-zero count breaks ties deterministically (`ep01` < `ep1`).
            let by_zeros = r_digits.len().cmp(&l_digits.len());
            if by_zeros != Ordering::Equal {
                return by_zeros;
            }
            continue;
        }
        let l_lower = lc.to_lowercase().next().unwrap_or(lc);
        let r_lower = rc.to_lowercase().next().unwrap_or(rc);
        let ord = l_lower.cmp(&r_lower);
        if ord != Ordering::Equal {
            return ord;
        }
        li += 1;
        ri += 1;
    }
    let by_len = left_chars.len().cmp(&right_chars.len());
    if by_len != Ordering::Equal {
        return by_len;
    }
    left.cmp(right)
}

/// Builds a natural-sorted playlist from candidates, keeping playable files
/// and de-duplicating by `(info_hash, file_index)`.
#[must_use]
pub fn build_playlist(candidates: impl IntoIterator<Item = MediaCandidate>) -> Vec<PlaybackEntry> {
    let mut entries: Vec<PlaybackEntry> = Vec::new();
    for candidate in candidates {
        if !is_playable_media(Path::new(&candidate.path)) {
            continue;
        }
        if entries.iter().any(|entry| {
            entry.info_hash == candidate.info_hash && entry.file_index == candidate.file_index
        }) {
            continue;
        }
        entries.push(PlaybackEntry {
            info_hash: candidate.info_hash,
            file_index: candidate.file_index,
            title: candidate.title,
            path: candidate.path,
            length_bytes: candidate.length_bytes,
        });
    }
    entries.sort_by(|left, right| {
        natural_cmp(&left.path, &right.path)
            .then_with(|| left.info_hash.cmp(&right.info_hash))
            .then_with(|| left.file_index.cmp(&right.file_index))
    });
    entries
}

/// Returns the index of the next playlist entry, if any.
#[must_use]
pub fn next_entry_index(current: usize, len: usize) -> Option<usize> {
    let next = current.checked_add(1)?;
    (next < len).then_some(next)
}

/// Returns `true` when a position is at or beyond 90% of a known positive
/// duration.
#[must_use]
pub fn is_watched(position_ms: u64, duration_ms: u64) -> bool {
    if duration_ms == 0 {
        return false;
    }
    u128::from(position_ms).saturating_mul(100)
        >= u128::from(duration_ms).saturating_mul(u128::from(WATCHED_PERCENT))
}

/// Effective resume position: watched or near-end positions restart at zero;
/// otherwise the stored position is clamped to a known duration.
#[must_use]
pub fn resume_position_ms(position_ms: u64, duration_ms: u64, watched: bool) -> u64 {
    if watched || is_watched(position_ms, duration_ms) {
        return 0;
    }
    if duration_ms > 0 {
        position_ms.min(duration_ms)
    } else {
        position_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(byte: u8) -> InfoHash {
        InfoHash::from_bytes([byte; 20])
    }

    #[test]
    fn natural_sort_orders_episodes_numerically() {
        let mut names = vec![
            "ep10.mp4",
            "ep2.mp4",
            "ep1.mp4",
            "Episode 03.mkv",
            "episode 2.mkv",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec![
                "ep1.mp4",
                "ep2.mp4",
                "ep10.mp4",
                "episode 2.mkv",
                "Episode 03.mkv"
            ]
        );
        assert_eq!(natural_cmp("ep01", "ep1"), Ordering::Less);
        assert_eq!(natural_cmp("a2b10", "a2b2"), Ordering::Greater);
        assert_eq!(natural_cmp("same", "same"), Ordering::Equal);
    }

    #[test]
    fn playlist_filters_non_media_dedupes_and_sorts() {
        let entries = build_playlist([
            MediaCandidate {
                info_hash: hash(1),
                file_index: FileIndex::new(0),
                path: "show/ep10.mp4".to_owned(),
                title: "ep10.mp4".to_owned(),
                length_bytes: 10,
            },
            MediaCandidate {
                info_hash: hash(1),
                file_index: FileIndex::new(1),
                path: "show/ep2.mp4".to_owned(),
                title: "ep2.mp4".to_owned(),
                length_bytes: 10,
            },
            MediaCandidate {
                info_hash: hash(1),
                file_index: FileIndex::new(2),
                path: "show/readme.txt".to_owned(),
                title: "readme.txt".to_owned(),
                length_bytes: 1,
            },
            MediaCandidate {
                info_hash: hash(1),
                file_index: FileIndex::new(1),
                path: "show/ep2.mp4".to_owned(),
                title: "ep2.mp4".to_owned(),
                length_bytes: 10,
            },
            MediaCandidate {
                info_hash: hash(2),
                file_index: FileIndex::new(0),
                path: "show/ep1.mp4".to_owned(),
                title: "ep1.mp4".to_owned(),
                length_bytes: 10,
            },
        ]);
        let paths: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(paths, vec!["show/ep1.mp4", "show/ep2.mp4", "show/ep10.mp4"]);
        assert_eq!(next_entry_index(0, entries.len()), Some(1));
        assert_eq!(next_entry_index(2, entries.len()), None);
        assert_eq!(next_entry_index(usize::MAX, entries.len()), None);
    }

    #[test]
    fn watched_threshold_and_resume_rules() {
        assert!(!is_watched(899, 1000));
        assert!(is_watched(900, 1000));
        assert!(is_watched(1000, 1000));
        assert!(!is_watched(500, 0));
        assert_eq!(resume_position_ms(840, 1000, false), 840);
        assert_eq!(resume_position_ms(900, 1000, false), 0);
        assert_eq!(resume_position_ms(50, 1000, true), 0);
        assert_eq!(resume_position_ms(2000, 1000, false), 0);
        assert_eq!(resume_position_ms(1200, 0, false), 1200);
        assert_eq!(resume_position_ms(0, 0, false), 0);
    }

    #[test]
    fn playable_extensions_are_case_insensitive() {
        assert!(is_playable_media(Path::new("A.MKV")));
        assert!(is_playable_media(Path::new("song.flac")));
        assert!(!is_playable_media(Path::new("notes.txt")));
        assert!(!is_playable_media(Path::new("no_extension")));
    }
}
