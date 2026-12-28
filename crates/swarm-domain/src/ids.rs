//! Strongly typed identifiers used across the workspace.

use std::fmt;
use std::num::NonZeroU64;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Errors produced when parsing an [`InfoHash`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InfoHashError {
    /// The input was neither 40 hexadecimal characters nor 32 base32 characters.
    #[error("info hash must be 40 hex or 32 base32 characters")]
    InvalidLength,
    /// The input contained a character outside the selected encoding.
    #[error("info hash contains invalid characters")]
    InvalidCharacter,
}

/// A BitTorrent v1 (SHA-1) info hash: exactly 20 bytes.
///
/// Text form is lowercase hexadecimal; parsing accepts either 40 hex digits
/// (either case) or 32 unpadded RFC 4648 base32 characters (either case), the
/// two encodings used by `xt=urn:btih:` magnet parameters.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InfoHash([u8; 20]);

impl InfoHash {
    /// Number of hexadecimal characters in the canonical text form.
    pub const HEX_LEN: usize = 40;
    /// Number of base32 characters in the legacy text form.
    pub const BASE32_LEN: usize = 32;

    /// Wraps raw hash bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 20]) -> Self {
        Self(bytes)
    }

    /// Returns the raw hash bytes.
    #[must_use]
    pub const fn into_bytes(self) -> [u8; 20] {
        self.0
    }

    /// Borrows the raw hash bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }

    /// Parses a hash from raw bytes, rejecting lengths other than 20.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, InfoHashError> {
        let array = <[u8; 20]>::try_from(bytes).map_err(|_| InfoHashError::InvalidLength)?;
        Ok(Self(array))
    }

    /// Returns the canonical lowercase hexadecimal text form.
    #[must_use]
    pub fn to_hex(self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Display for InfoHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&hex::encode(self.0))
    }
}

impl fmt::Debug for InfoHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "InfoHash({})", hex::encode(self.0))
    }
}

impl FromStr for InfoHash {
    type Err = InfoHashError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let bytes = input.as_bytes();
        match bytes.len() {
            Self::HEX_LEN => {
                if !bytes.iter().all(u8::is_ascii_hexdigit) {
                    return Err(InfoHashError::InvalidCharacter);
                }
                let decoded = hex::decode(input).map_err(|_| InfoHashError::InvalidCharacter)?;
                Self::from_slice(&decoded)
            }
            Self::BASE32_LEN => decode_base32(bytes),
            _ => Err(InfoHashError::InvalidLength),
        }
    }
}

/// Decodes 32 RFC 4648 base32 characters into 20 bytes without padding.
fn decode_base32(bytes: &[u8]) -> Result<InfoHash, InfoHashError> {
    let mut out = [0u8; 20];
    let mut accumulator: u32 = 0;
    let mut buffered_bits: u32 = 0;
    let mut written = 0usize;
    for &byte in bytes {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return Err(InfoHashError::InvalidCharacter),
        };
        accumulator = (accumulator << 5) | u32::from(value);
        buffered_bits += 5;
        if buffered_bits >= 8 {
            buffered_bits -= 8;
            let masked = (accumulator >> buffered_bits) & 0xFF;
            let decoded = u8::try_from(masked).map_err(|_| InfoHashError::InvalidCharacter)?;
            let slot = out.get_mut(written).ok_or(InfoHashError::InvalidLength)?;
            *slot = decoded;
            written += 1;
        }
    }
    if written != out.len() {
        return Err(InfoHashError::InvalidLength);
    }
    Ok(InfoHash(out))
}

impl Serialize for InfoHash {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex::encode(self.0))
    }
}

impl<'de> Deserialize<'de> for InfoHash {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_str(&text).map_err(serde::de::Error::custom)
    }
}

/// Errors produced when constructing a [`TorrentId`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TorrentIdError {
    /// Identifiers start at one; zero is never a valid identifier.
    #[error("torrent id must be greater than zero")]
    Zero,
    /// The text was not a decimal integer in the valid range.
    #[error("torrent id must be a positive integer")]
    Invalid,
}

/// App-level identifier of a torrent managed by Swarm.
///
/// Distinct from [`InfoHash`]: a user can remove and re-add the same torrent,
/// receiving a new identifier while the core keeps stable references. Stored
/// as a positive 64-bit integer; zero is rejected so it can never collide
/// with database defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u64", into = "u64")]
pub struct TorrentId(NonZeroU64);

impl TorrentId {
    /// Creates an identifier from a non-zero integer.
    #[must_use]
    pub const fn new(value: NonZeroU64) -> Self {
        Self(value)
    }

    /// Creates an identifier, rejecting zero.
    pub fn from_u64(value: u64) -> Result<Self, TorrentIdError> {
        NonZeroU64::new(value).map(Self).ok_or(TorrentIdError::Zero)
    }

    /// Returns the identifier as a plain integer.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for TorrentId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl FromStr for TorrentId {
    type Err = TorrentIdError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let value = input.parse::<u64>().map_err(|_| TorrentIdError::Invalid)?;
        Self::from_u64(value).map_err(|_| TorrentIdError::Invalid)
    }
}

impl TryFrom<u64> for TorrentId {
    type Error = TorrentIdError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        Self::from_u64(value)
    }
}

impl From<TorrentId> for u64 {
    fn from(value: TorrentId) -> Self {
        value.get()
    }
}

/// Zero-based index of a file inside a torrent's file list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileIndex(u32);

impl FileIndex {
    /// Wraps a zero-based file index.
    #[must_use]
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// Returns the zero-based file index.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Converts to `usize` for indexing collections.
    ///
    /// All supported targets have a pointer width of at least 32 bits, so the
    /// conversion is lossless; the fallback only exists for exotic targets.
    #[must_use]
    pub fn as_usize(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

impl fmt::Display for FileIndex {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::{FileIndex, InfoHash, InfoHashError, TorrentId, TorrentIdError};

    #[test]
    fn parses_hex_case_insensitively_and_displays_lowercase() {
        let text = "0123456789abcdef0123456789abcdef01234567";
        let hash = InfoHash::from_str(text).expect("valid hex hash");
        assert_eq!(hash.to_hex(), text);
        assert_eq!(
            InfoHash::from_str(&text.to_uppercase())
                .expect("uppercase hex")
                .to_hex(),
            text
        );
        assert_eq!(hash.to_string(), text);
    }

    #[test]
    fn parses_base32_into_the_same_bytes_as_hex() {
        let zero = InfoHash::from_str(&"A".repeat(32)).expect("base32 zero hash");
        assert_eq!(zero.into_bytes(), [0u8; 20]);
        let ones = InfoHash::from_str(&"7".repeat(32)).expect("base32 all-ones hash");
        assert_eq!(ones.into_bytes(), [0xFFu8; 20]);
        let lower = InfoHash::from_str(&"a".repeat(32)).expect("lowercase base32");
        assert_eq!(lower, zero);

        // SHA-1("abc") = a9993e364706816aba3e25717850c26c9cd0d89d
        // base32 encoding of those bytes is VGMT4NSHA2AWVOR6EVYXQUGCNSONBWE5.
        let known =
            InfoHash::from_str("VGMT4NSHA2AWVOR6EVYXQUGCNSONBWE5").expect("known base32 vector");
        assert_eq!(known.to_hex(), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn rejects_wrong_lengths_and_bad_alphabet_characters() {
        assert_eq!(InfoHash::from_str("abc"), Err(InfoHashError::InvalidLength));
        assert_eq!(
            InfoHash::from_str(&"0".repeat(39)),
            Err(InfoHashError::InvalidLength)
        );
        assert_eq!(
            InfoHash::from_str(&"g".repeat(40)),
            Err(InfoHashError::InvalidCharacter)
        );
        // base32 '1', '0', '8', '9' are not in the RFC 4648 alphabet.
        assert_eq!(
            InfoHash::from_str(&"1".repeat(32)),
            Err(InfoHashError::InvalidCharacter)
        );
        assert_eq!(
            InfoHash::from_slice(&[0u8; 19]),
            Err(InfoHashError::InvalidLength)
        );
    }

    #[test]
    fn info_hash_serde_round_trips_as_lowercase_hex() {
        let hash = InfoHash::from_bytes([0xAB; 20]);
        let json = serde_json::to_string(&hash).expect("serialize");
        assert_eq!(json, format!("\"{}\"", "ab".repeat(20)));
        let parsed: InfoHash = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, hash);
        assert!(serde_json::from_str::<InfoHash>("\"zz\"").is_err());
    }

    #[test]
    fn torrent_id_rejects_zero_and_round_trips() {
        assert_eq!(TorrentId::from_u64(0), Err(TorrentIdError::Zero));
        let id = TorrentId::from_u64(42).expect("positive id");
        assert_eq!(id.get(), 42);
        assert_eq!(id.to_string(), "42");
        assert_eq!(TorrentId::from_str("42"), Ok(id));
        assert_eq!(TorrentId::from_str("0"), Err(TorrentIdError::Invalid));
        assert_eq!(TorrentId::from_str("-1"), Err(TorrentIdError::Invalid));
        let json = serde_json::to_string(&id).expect("serialize");
        assert_eq!(json, "42");
        assert!(serde_json::from_str::<TorrentId>("0").is_err());
    }

    #[test]
    fn file_index_conversions_are_lossless_for_supported_values() {
        let index = FileIndex::new(7);
        assert_eq!(index.get(), 7);
        assert_eq!(index.as_usize(), 7);
        assert_eq!(index.to_string(), "7");
    }
}
