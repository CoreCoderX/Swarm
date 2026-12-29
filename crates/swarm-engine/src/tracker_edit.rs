//! Minimal bencode editing for the torrent top-level dictionary.
//!
//! The backend merges `AddTorrentOptions::trackers` with the trackers embedded
//! in the torrent file, so replacing a torrent's tracker list requires
//! rewriting its `announce` and `announce-list` fields while leaving every
//! other field (and especially the raw `info` dictionary that determines the
//! info hash) byte-for-byte intact.

/// Replaces the top-level `announce` and `announce-list` entries of a bencoded
/// torrent with exactly `trackers`.
///
/// Returns an error when `torrent_bytes` is not a valid top-level bencode
/// dictionary containing well-formed values.
///
/// # Errors
///
/// Returns `Err(())` when the input cannot be parsed safely.
pub(crate) fn rewrite_trackers(torrent_bytes: &[u8], trackers: &[String]) -> Result<Vec<u8>, ()> {
    if torrent_bytes.first() != Some(&b'd') {
        return Err(());
    }
    let mut cursor = 1;
    let mut entries: Vec<(&[u8], &[u8])> = Vec::new();
    while torrent_bytes.get(cursor) != Some(&b'e') {
        let key = parse_byte_string(torrent_bytes, &mut cursor)?;
        let value_start = cursor;
        skip_value(torrent_bytes, &mut cursor)?;
        let value = torrent_bytes.get(value_start..cursor).ok_or(())?;
        if key != b"announce" && key != b"announce-list" {
            entries.push((key, value));
        }
    }
    if cursor + 1 != torrent_bytes.len() {
        return Err(());
    }

    let announce_value;
    let announce_list_value;
    if let Some(first) = trackers.first() {
        announce_value = encode_byte_string(first.as_bytes());
        // `announce-list` is a list of tiers; Swarm writes a single tier that
        // contains every tracker, matching the backend's own serializer.
        let mut list = Vec::with_capacity(trackers.len() + 4);
        list.push(b'l');
        list.push(b'l');
        for tracker in trackers {
            list.extend_from_slice(&encode_byte_string(tracker.as_bytes()));
        }
        list.push(b'e');
        list.push(b'e');
        announce_list_value = list;
        entries.push((b"announce", announce_value.as_slice()));
        entries.push((b"announce-list", announce_list_value.as_slice()));
    }
    entries.sort_by(|left, right| left.0.cmp(right.0));
    let mut out = Vec::with_capacity(torrent_bytes.len() + 64);
    out.push(b'd');
    for (key, value) in entries {
        out.extend_from_slice(&encode_byte_string(key));
        out.extend_from_slice(value);
    }
    out.push(b'e');
    Ok(out)
}

fn encode_byte_string(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 12);
    out.extend_from_slice(bytes.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(bytes);
    out
}

/// Parses `<length>:<bytes>` and advances `cursor` past the value, returning
/// the byte payload.
fn parse_byte_string<'a>(bytes: &'a [u8], cursor: &mut usize) -> Result<&'a [u8], ()> {
    let start = *cursor;
    while let Some(byte) = bytes.get(*cursor) {
        if byte.is_ascii_digit() {
            *cursor += 1;
        } else {
            break;
        }
    }
    if *cursor == start || bytes.get(*cursor) != Some(&b':') {
        return Err(());
    }
    let length_text = bytes.get(start..*cursor).ok_or(())?;
    let length: usize = std::str::from_utf8(length_text)
        .map_err(|_| ())?
        .parse()
        .map_err(|_| ())?;
    let payload_start = *cursor + 1;
    let payload_end = payload_start.checked_add(length).ok_or(())?;
    let payload = bytes.get(payload_start..payload_end).ok_or(())?;
    *cursor = payload_end;
    Ok(payload)
}

fn skip_value(bytes: &[u8], cursor: &mut usize) -> Result<(), ()> {
    match bytes.get(*cursor) {
        Some(b'i') => {
            let digits_start = cursor.checked_add(1).ok_or(())?;
            let rest = bytes.get(digits_start..).ok_or(())?;
            let end = rest.iter().position(|byte| *byte == b'e').ok_or(())?;
            let digits_end = digits_start.checked_add(end).ok_or(())?;
            let digits = bytes.get(digits_start..digits_end).ok_or(())?;
            if digits.is_empty()
                || digits
                    .iter()
                    .enumerate()
                    .any(|(index, byte)| !(byte.is_ascii_digit() || (index == 0 && *byte == b'-')))
            {
                return Err(());
            }
            *cursor = digits_end.checked_add(1).ok_or(())?;
            Ok(())
        }
        Some(b'l') => {
            *cursor += 1;
            while bytes.get(*cursor) != Some(&b'e') {
                skip_value(bytes, cursor)?;
            }
            *cursor += 1;
            Ok(())
        }
        Some(b'd') => {
            *cursor += 1;
            while bytes.get(*cursor) != Some(&b'e') {
                parse_byte_string(bytes, cursor)?;
                skip_value(bytes, cursor)?;
            }
            *cursor += 1;
            Ok(())
        }
        Some(byte) if byte.is_ascii_digit() => {
            parse_byte_string(bytes, cursor)?;
            Ok(())
        }
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{encode_byte_string, rewrite_trackers};

    fn entry(out: &mut Vec<u8>, key: &[u8], value: &[u8]) {
        out.extend_from_slice(&encode_byte_string(key));
        out.extend_from_slice(value);
    }

    // Minimal torrent: dict with announce, announce-list, comment, and a raw
    // info dict that must remain byte-for-byte identical.
    fn torrent() -> Vec<u8> {
        let mut out = vec![b'd'];
        entry(&mut out, b"announce", b"19:http://old.test/ann");
        entry(&mut out, b"announce-list", b"ll19:http://old.test/annee");
        entry(&mut out, b"comment", b"2:hi");
        entry(
            &mut out,
            b"info",
            b"d6:lengthi5e4:name1:x12:piece lengthi4e6:pieces1:pe",
        );
        out.push(b'e');
        out
    }

    #[test]
    fn preserves_info_and_other_fields() {
        let original = torrent();
        let rewritten =
            rewrite_trackers(&original, &["http://new.test/announce".to_owned()]).expect("rewrite");
        assert!(rewritten.starts_with(b"d8:announce24:http://new.test/announce13:announce-listll"));
        assert!(rewritten.ends_with(b"4:infod6:lengthi5e4:name1:x12:piece lengthi4e6:pieces1:pee"));
        let info = b"4:infod6:lengthi5e4:name1:x12:piece lengthi4e6:pieces1:pe";
        assert!(rewritten.windows(info.len()).any(|window| window == info));
        assert!(
            rewritten
                .windows(b"7:comment2:hi".len())
                .any(|window| window == b"7:comment2:hi")
        );
        assert!(
            !rewritten
                .windows(b"http://old.test/ann".len())
                .any(|window| window == b"http://old.test/ann")
        );
    }

    #[test]
    fn empty_trackers_remove_announce_fields() {
        let rewritten = rewrite_trackers(&torrent(), &[]).expect("rewrite");
        assert!(!rewritten.windows(8).any(|window| window == b"announce"));
        assert!(
            rewritten
                .windows(b"4:infod6:lengthi5e".len())
                .any(|window| window == b"4:infod6:lengthi5e")
        );
    }

    #[test]
    fn multiple_trackers_are_a_single_tier() {
        let trackers = vec![
            "http://a.test/announce".to_owned(),
            "udp://b.test:6969/announce".to_owned(),
        ];
        let rewritten = rewrite_trackers(&torrent(), &trackers).expect("rewrite");
        let announce_list =
            b"13:announce-listll22:http://a.test/announce26:udp://b.test:6969/announceee";
        assert!(
            rewritten
                .windows(announce_list.len())
                .any(|window| window == announce_list)
        );
    }

    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn created_torrent_bytes_round_trip_through_backend_parser() {
        let workspace = tempfile::tempdir().expect("tempdir");
        std::fs::write(workspace.path().join("a.bin"), b"hello world").expect("write");
        let created = crate::testing::create_torrent_bytes(
            &workspace.path().join("a.bin"),
            None,
            vec!["http://127.0.0.1:9/announce".to_owned()],
            16_384,
        )
        .await
        .expect("create");
        let rewritten = rewrite_trackers(
            &created.bytes,
            &["http://tracker2.example:8080/announce".to_owned()],
        )
        .expect("rewrite");
        let parsed = librqbit::torrent_from_bytes(&rewritten).expect("bencode parse");
        assert_eq!(parsed.info_hash.as_string(), created.info_hash.to_hex());
        let announces: Vec<String> = parsed
            .iter_announce()
            .map(|value| {
                let raw: &[u8] = value.as_ref();
                String::from_utf8(raw.to_vec()).expect("utf8")
            })
            .collect();
        assert_eq!(announces, vec!["http://tracker2.example:8080/announce"]);
    }

    #[test]
    fn rejects_malformed_input() {
        assert!(rewrite_trackers(b"not-bencode", &[]).is_err());
        assert!(rewrite_trackers(b"d4:infoi1e", &[]).is_err());
        assert!(rewrite_trackers(b"d3:abce", &[]).is_err());
        assert!(rewrite_trackers(b"d4:infod6:lengthi5eeextra", &[]).is_err());
        let mut reordered = Vec::new();
        reordered.push(b'd');
        entry(&mut reordered, b"comment", b"2:hi");
        entry(&mut reordered, b"info", b"d6:lengthi5ee");
        reordered.push(b'e');
        assert!(rewrite_trackers(&reordered, &["http://a.test/ann".to_owned()]).is_ok());
    }
}
