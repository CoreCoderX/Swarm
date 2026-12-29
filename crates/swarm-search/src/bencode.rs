//! Minimal strict bencode reader used to validate `.torrent` downloads.
//!
//! The search transport does not trust downloaded `.torrent` bytes until they
//! decode as a bounded bencode document whose `info` dictionary is a plausible
//! BitTorrent v1 info dictionary and whose SHA-1 matches the advertised info
//! hash (when one was supplied).

use bytes::Bytes;
use sha1::{Digest, Sha1};
use swarm_domain::InfoHash;

use crate::model::ValidatedTorrent;

const MAX_BENCODE_DEPTH: usize = 32;
const MAX_BENCODE_ITEMS: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Value<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<Spanned<'a>>),
    Dict(Vec<(&'a [u8], Spanned<'a>)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Spanned<'a> {
    value: Value<'a>,
    start: usize,
    end: usize,
}

/// Why downloaded torrent bytes were rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TorrentValidationError {
    Malformed,
    MissingInfo,
    InvalidInfo,
    InfoHashMismatch,
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
    items: usize,
}

impl<'a> Parser<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            items: 0,
        }
    }

    fn parse_document(mut self) -> Result<Spanned<'a>, TorrentValidationError> {
        let value = self.parse_value(0)?;
        if self.pos != self.data.len() {
            return Err(TorrentValidationError::Malformed);
        }
        Ok(value)
    }

    fn count_item(&mut self) -> Result<(), TorrentValidationError> {
        self.items = self.items.saturating_add(1);
        if self.items > MAX_BENCODE_ITEMS {
            Err(TorrentValidationError::Malformed)
        } else {
            Ok(())
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Spanned<'a>, TorrentValidationError> {
        if depth > MAX_BENCODE_DEPTH {
            return Err(TorrentValidationError::Malformed);
        }
        self.count_item()?;
        let start = self.pos;
        let byte = *self
            .data
            .get(start)
            .ok_or(TorrentValidationError::Malformed)?;
        let value = match byte {
            b'i' => Value::Int(self.parse_integer()?),
            b'l' => Value::List(self.parse_list(depth)?),
            b'd' => Value::Dict(self.parse_dict(depth)?),
            b'0'..=b'9' => Value::Bytes(self.parse_bytes()?),
            _ => return Err(TorrentValidationError::Malformed),
        };
        Ok(Spanned {
            value,
            start,
            end: self.pos,
        })
    }

    fn parse_integer(&mut self) -> Result<i64, TorrentValidationError> {
        // Skip 'i'.
        let bytes_start = self.pos.saturating_add(1);
        let end = self
            .data
            .get(bytes_start..)
            .and_then(|rest| rest.iter().position(|byte| *byte == b'e'))
            .map(|offset| bytes_start.saturating_add(offset))
            .ok_or(TorrentValidationError::Malformed)?;
        let raw = self
            .data
            .get(bytes_start..end)
            .ok_or(TorrentValidationError::Malformed)?;
        let text = std::str::from_utf8(raw).map_err(|_| TorrentValidationError::Malformed)?;
        if text.is_empty()
            || (text.len() > 1 && text.starts_with('0'))
            || text.starts_with("-0")
            || (text.starts_with('-') && text.len() == 1)
        {
            return Err(TorrentValidationError::Malformed);
        }
        let value = text
            .parse::<i64>()
            .map_err(|_| TorrentValidationError::Malformed)?;
        self.pos = end.saturating_add(1);
        Ok(value)
    }

    fn parse_bytes(&mut self) -> Result<&'a [u8], TorrentValidationError> {
        let start = self.pos;
        let colon = self
            .data
            .get(start..)
            .and_then(|rest| rest.iter().position(|byte| *byte == b':'))
            .map(|offset| start.saturating_add(offset))
            .ok_or(TorrentValidationError::Malformed)?;
        let length_raw = self
            .data
            .get(start..colon)
            .ok_or(TorrentValidationError::Malformed)?;
        if length_raw.is_empty()
            || (length_raw.len() > 1 && length_raw.first() == Some(&b'0'))
            || !length_raw.iter().all(u8::is_ascii_digit)
        {
            return Err(TorrentValidationError::Malformed);
        }
        let length_text =
            std::str::from_utf8(length_raw).map_err(|_| TorrentValidationError::Malformed)?;
        let length = length_text
            .parse::<usize>()
            .map_err(|_| TorrentValidationError::Malformed)?;
        let bytes_start = colon.saturating_add(1);
        let bytes_end = bytes_start
            .checked_add(length)
            .ok_or(TorrentValidationError::Malformed)?;
        let bytes = self
            .data
            .get(bytes_start..bytes_end)
            .ok_or(TorrentValidationError::Malformed)?;
        self.pos = bytes_end;
        Ok(bytes)
    }

    fn parse_list(&mut self, depth: usize) -> Result<Vec<Spanned<'a>>, TorrentValidationError> {
        self.pos = self.pos.saturating_add(1);
        let mut items = Vec::new();
        loop {
            let next = *self
                .data
                .get(self.pos)
                .ok_or(TorrentValidationError::Malformed)?;
            if next == b'e' {
                self.pos = self.pos.saturating_add(1);
                return Ok(items);
            }
            let value = self.parse_value(depth.saturating_add(1))?;
            items.push(value);
        }
    }

    fn parse_dict(
        &mut self,
        depth: usize,
    ) -> Result<Vec<(&'a [u8], Spanned<'a>)>, TorrentValidationError> {
        self.pos = self.pos.saturating_add(1);
        let mut entries: Vec<(&'a [u8], Spanned<'a>)> = Vec::new();
        loop {
            let next = *self
                .data
                .get(self.pos)
                .ok_or(TorrentValidationError::Malformed)?;
            if next == b'e' {
                self.pos = self.pos.saturating_add(1);
                return Ok(entries);
            }
            if !next.is_ascii_digit() {
                return Err(TorrentValidationError::Malformed);
            }
            self.count_item()?;
            let key = self.parse_bytes()?;
            if entries.iter().any(|(existing, _)| *existing == key) {
                return Err(TorrentValidationError::Malformed);
            }
            let value = self.parse_value(depth.saturating_add(1))?;
            entries.push((key, value));
        }
    }
}

fn dict_get<'a, 'b>(entries: &'b [(&'a [u8], Spanned<'a>)], key: &[u8]) -> Option<&'b Spanned<'a>> {
    entries
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| value)
}

fn as_dict<'a, 'b>(value: &'b Spanned<'a>) -> Option<&'b [(&'a [u8], Spanned<'a>)]> {
    match &value.value {
        Value::Dict(entries) => Some(entries.as_slice()),
        _ => None,
    }
}

fn as_bytes<'a>(value: &Spanned<'a>) -> Option<&'a [u8]> {
    match &value.value {
        Value::Bytes(bytes) => Some(*bytes),
        _ => None,
    }
}

fn as_int(value: &Spanned<'_>) -> Option<i64> {
    match &value.value {
        Value::Int(int) => Some(*int),
        _ => None,
    }
}

fn non_empty_bytes(value: Option<&Spanned<'_>>) -> bool {
    value
        .and_then(as_bytes)
        .is_some_and(|bytes| !bytes.is_empty())
}

fn validate_info(entries: &[(&[u8], Spanned<'_>)]) -> Result<(), TorrentValidationError> {
    let invalid = || TorrentValidationError::InvalidInfo;
    if !non_empty_bytes(dict_get(entries, b"name").or_else(|| dict_get(entries, b"name.utf-8"))) {
        return Err(invalid());
    }
    let piece_length = dict_get(entries, b"piece length")
        .and_then(as_int)
        .filter(|length| *length > 0)
        .ok_or_else(invalid)?;
    let pieces = dict_get(entries, b"pieces")
        .and_then(as_bytes)
        .filter(|pieces| !pieces.is_empty() && pieces.len() % 20 == 0)
        .ok_or_else(invalid)?;
    if pieces.len() / 20 > 2_000_000 {
        return Err(invalid());
    }
    let _ = piece_length;
    let has_single_file = match dict_get(entries, b"length") {
        Some(value) => as_int(value).is_some_and(|length| length >= 0),
        None => false,
    };
    let has_files = match dict_get(entries, b"files") {
        Some(value) => match &value.value {
            Value::List(files) => {
                !files.is_empty() && files.iter().all(|file| validate_file_entry(file).is_ok())
            }
            _ => false,
        },
        None => false,
    };
    if has_single_file == has_files {
        // Exactly one of single-file length or multi-file files must be valid.
        return Err(invalid());
    }
    Ok(())
}

fn validate_file_entry(file: &Spanned<'_>) -> Result<(), TorrentValidationError> {
    let entries = as_dict(file).ok_or(TorrentValidationError::InvalidInfo)?;
    let length = dict_get(entries, b"length")
        .and_then(as_int)
        .filter(|length| *length >= 0)
        .ok_or(TorrentValidationError::InvalidInfo)?;
    let _ = length;
    let path = match dict_get(entries, b"path.utf-8").or_else(|| dict_get(entries, b"path")) {
        Some(Spanned {
            value: Value::List(parts),
            ..
        }) if !parts.is_empty() => parts,
        _ => return Err(TorrentValidationError::InvalidInfo),
    };
    if path
        .iter()
        .any(|part| as_bytes(part).is_none_or(<[u8]>::is_empty))
    {
        return Err(TorrentValidationError::InvalidInfo);
    }
    Ok(())
}

/// Validates a downloaded `.torrent` payload and computes its v1 info hash.
pub(crate) fn validate_torrent(
    bytes: Bytes,
    expected_hash: Option<InfoHash>,
) -> Result<ValidatedTorrent, TorrentValidationError> {
    let document = Parser::new(bytes.as_ref())
        .parse_document()
        .map_err(|_| TorrentValidationError::Malformed)?;
    let top = as_dict(&document).ok_or(TorrentValidationError::Malformed)?;
    let info = dict_get(top, b"info").ok_or(TorrentValidationError::MissingInfo)?;
    let info_entries = as_dict(info).ok_or(TorrentValidationError::InvalidInfo)?;
    validate_info(info_entries)?;
    let raw_info = bytes
        .get(info.start..info.end)
        .ok_or(TorrentValidationError::Malformed)?;
    let digest = Sha1::digest(raw_info);
    let digest_bytes: [u8; 20] = digest.into();
    let computed = InfoHash::from_bytes(digest_bytes);
    if expected_hash.is_some_and(|expected| expected != computed) {
        return Err(TorrentValidationError::InfoHashMismatch);
    }
    Ok(ValidatedTorrent {
        bytes,
        info_hash: computed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROWLARR_FIXTURE: &[u8] = include_bytes!("../../../fixtures/prowlarr/download.torrent");
    const FIXTURE_HASH: &str = "e518da0db3c42d45b23fcac724077c37b2b1278b";

    #[test]
    fn validates_fixture_torrent_and_computes_expected_hash() {
        let expected = FIXTURE_HASH.parse::<InfoHash>().expect("fixture hash");
        let validated =
            validate_torrent(Bytes::from_static(PROWLARR_FIXTURE), Some(expected)).expect("valid");
        assert_eq!(validated.info_hash, expected);
        assert_eq!(validated.bytes.as_ref(), PROWLARR_FIXTURE);
    }

    #[test]
    fn rejects_mismatched_advertised_hash() {
        let other = "0123456789abcdef0123456789abcdef01234567"
            .parse::<InfoHash>()
            .expect("hash");
        assert_eq!(
            validate_torrent(Bytes::from_static(PROWLARR_FIXTURE), Some(other)),
            Err(TorrentValidationError::InfoHashMismatch)
        );
    }

    #[test]
    fn rejects_malformed_and_incomplete_torrents() {
        for garbage in [
            b"".as_slice(),
            b"d",
            b"i1e",
            b"d4:infoi1ee",
            b"d4:infod4:name1:aee",
        ] {
            assert!(
                validate_torrent(Bytes::copy_from_slice(garbage), None).is_err(),
                "{garbage:?} must be rejected"
            );
        }
        // Missing info key.
        assert_eq!(
            validate_torrent(Bytes::from_static(b"d4:name1:ae"), None),
            Err(TorrentValidationError::MissingInfo)
        );
        // Trailing bytes after the top-level dictionary.
        let mut trailing = PROWLARR_FIXTURE.to_vec();
        trailing.push(b'0');
        assert_eq!(
            validate_torrent(Bytes::from(trailing), None),
            Err(TorrentValidationError::Malformed)
        );
    }

    #[test]
    fn enforces_depth_and_duplicate_key_rules() {
        let deep = format!("{}0:e", "l".repeat(40));
        assert_eq!(
            validate_torrent(Bytes::from(deep), None),
            Err(TorrentValidationError::Malformed)
        );
        let duplicate = b"d1:ai1e1:ai2ee";
        assert_eq!(
            validate_torrent(Bytes::from_static(duplicate), None),
            Err(TorrentValidationError::Malformed)
        );
    }
}
