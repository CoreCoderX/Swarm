//! Strict parser and validator for BitTorrent v1 magnet links.

use std::fmt;
use std::str::FromStr;

use url::Url;

use crate::ids::{InfoHash, InfoHashError};

/// Maximum accepted magnet URI length in bytes.
pub const MAX_MAGNET_BYTES: usize = 16_384;

/// Maximum number of unique tracker URLs accepted in one magnet URI.
pub const MAX_MAGNET_TRACKERS: usize = 32;

/// Maximum display-name length in bytes.
const MAX_DISPLAY_NAME_BYTES: usize = 255;

/// Maximum tracker URL length in bytes.
const MAX_TRACKER_URL_BYTES: usize = 2_048;

/// Reasons a magnet URI can be rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MagnetError {
    /// The input was empty.
    #[error("magnet URI is empty")]
    Empty,
    /// The input exceeded [`MAX_MAGNET_BYTES`].
    #[error("magnet URI exceeds {max} bytes")]
    TooLong {
        /// Maximum accepted length in bytes.
        max: usize,
    },
    /// The input did not start with `magnet:?`.
    #[error("input is not a magnet URI")]
    NotMagnet,
    /// The query was syntactically malformed (raw whitespace, control
    /// characters, or a fragment delimiter).
    #[error("magnet URI query is malformed")]
    MalformedQuery,
    /// No `xt=urn:btih:...` parameter was present.
    #[error("magnet URI has no xt=urn:btih info hash")]
    MissingInfoHash,
    /// The `xt` info hash could not be parsed as a v1 hash.
    #[error("magnet URI info hash is invalid")]
    InvalidInfoHash(#[from] InfoHashError),
    /// More than one `xt` parameter was present.
    #[error("magnet URI has more than one info hash parameter")]
    DuplicateInfoHash,
    /// An `xt` parameter used a URN method other than `btih`.
    #[error("magnet URI uses an unsupported xt scheme")]
    UnsupportedXtScheme,
    /// An `xt` parameter carried a BitTorrent v2 hash (`btmh`), which is out of
    /// scope for v1.
    #[error("magnet URI uses an unsupported v2 info hash")]
    UnsupportedV2Hash,
    /// The `dn` display name was empty, too long, or contained control
    /// characters.
    #[error("magnet URI display name is invalid")]
    InvalidDisplayName,
    /// More than one `dn` parameter was present.
    #[error("magnet URI has more than one display name")]
    DuplicateDisplayName,
    /// A `tr` tracker URL was unparseable or used a disallowed scheme or
    /// embedded credentials.
    #[error("magnet URI tracker URL is invalid")]
    InvalidTracker,
    /// More than [`MAX_MAGNET_TRACKERS`] tracker parameters were present.
    #[error("magnet URI has more than {max} trackers")]
    TooManyTrackers {
        /// Maximum accepted tracker count.
        max: usize,
    },
}

impl MagnetError {
    /// Returns the stable machine token describing the violated rule.
    #[must_use]
    pub const fn rule(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooLong { .. } => "too_long",
            Self::NotMagnet => "not_magnet",
            Self::MalformedQuery => "malformed_query",
            Self::MissingInfoHash => "missing_info_hash",
            Self::InvalidInfoHash(_) => "invalid_info_hash",
            Self::DuplicateInfoHash => "duplicate_info_hash",
            Self::UnsupportedXtScheme => "unsupported_xt_scheme",
            Self::UnsupportedV2Hash => "unsupported_v2_hash",
            Self::InvalidDisplayName => "invalid_display_name",
            Self::DuplicateDisplayName => "duplicate_display_name",
            Self::InvalidTracker => "invalid_tracker",
            Self::TooManyTrackers { .. } => "too_many_trackers",
        }
    }
}

/// A validated BitTorrent v1 magnet link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnetLink {
    info_hash: InfoHash,
    display_name: Option<String>,
    trackers: Vec<String>,
}

impl MagnetLink {
    /// Parses and validates a magnet URI.
    pub fn parse(input: &str) -> Result<Self, MagnetError> {
        Self::from_str(input)
    }

    /// Returns the v1 info hash.
    #[must_use]
    pub const fn info_hash(&self) -> InfoHash {
        self.info_hash
    }

    /// Returns the optional display name (`dn`).
    #[must_use]
    pub fn display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }

    /// Returns the deduplicated, validated tracker URLs (`tr`) in input order.
    #[must_use]
    pub fn trackers(&self) -> &[String] {
        &self.trackers
    }

    /// Renders the canonical magnet URI (`xt`, then `dn`, then `tr`).
    #[must_use]
    pub fn to_uri(&self) -> String {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        serializer.append_pair("xt", &format!("urn:btih:{}", self.info_hash));
        if let Some(name) = &self.display_name {
            serializer.append_pair("dn", name);
        }
        for tracker in &self.trackers {
            serializer.append_pair("tr", tracker);
        }
        format!("magnet:?{}", serializer.finish())
    }
}

impl fmt::Display for MagnetLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_uri())
    }
}

impl FromStr for MagnetLink {
    type Err = MagnetError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input.is_empty() {
            return Err(MagnetError::Empty);
        }
        if input.len() > MAX_MAGNET_BYTES {
            return Err(MagnetError::TooLong {
                max: MAX_MAGNET_BYTES,
            });
        }
        let Some((scheme, rest)) = input.split_once(':') else {
            return Err(MagnetError::NotMagnet);
        };
        if !scheme.eq_ignore_ascii_case("magnet") {
            return Err(MagnetError::NotMagnet);
        }
        let Some(query) = rest.strip_prefix('?') else {
            return Err(MagnetError::NotMagnet);
        };
        if query
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte == b' ' || byte == b'#')
        {
            return Err(MagnetError::MalformedQuery);
        }

        let mut info_hash: Option<InfoHash> = None;
        let mut display_name: Option<String> = None;
        let mut trackers: Vec<String> = Vec::new();

        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "xt" => {
                    if info_hash.is_some() {
                        return Err(MagnetError::DuplicateInfoHash);
                    }
                    info_hash = Some(parse_xt(&value)?);
                }
                "dn" => {
                    if display_name.is_some() {
                        return Err(MagnetError::DuplicateDisplayName);
                    }
                    display_name = Some(validate_display_name(&value)?);
                }
                "tr" => {
                    if trackers.len() >= MAX_MAGNET_TRACKERS {
                        return Err(MagnetError::TooManyTrackers {
                            max: MAX_MAGNET_TRACKERS,
                        });
                    }
                    let normalized = validate_tracker(&value)?;
                    if !trackers.iter().any(|existing| existing == &normalized) {
                        trackers.push(normalized);
                    }
                }
                // Unknown parameters are ignored for forward compatibility with
                // BEP extensions (for example `xl`, `so`, `x.pe`, `ws`).
                _ => {}
            }
        }

        let info_hash = info_hash.ok_or(MagnetError::MissingInfoHash)?;
        Ok(Self {
            info_hash,
            display_name,
            trackers,
        })
    }
}

fn parse_xt(value: &str) -> Result<InfoHash, MagnetError> {
    if value.is_empty() {
        return Err(InfoHashError::InvalidLength.into());
    }
    let mut parts = value.split(':');
    let urn = parts.next().unwrap_or_default();
    let Some(method) = parts.next() else {
        return Err(MagnetError::UnsupportedXtScheme);
    };
    let Some(payload) = parts.next() else {
        return Err(MagnetError::UnsupportedXtScheme);
    };
    if parts.next().is_some() || !urn.eq_ignore_ascii_case("urn") {
        return Err(MagnetError::UnsupportedXtScheme);
    }
    if method.eq_ignore_ascii_case("btih") {
        InfoHash::from_str(payload).map_err(MagnetError::from)
    } else if method.eq_ignore_ascii_case("btmh") {
        Err(MagnetError::UnsupportedV2Hash)
    } else {
        Err(MagnetError::UnsupportedXtScheme)
    }
}

fn validate_display_name(value: &str) -> Result<String, MagnetError> {
    if value.is_empty()
        || value.len() > MAX_DISPLAY_NAME_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(MagnetError::InvalidDisplayName);
    }
    Ok(value.to_owned())
}

fn validate_tracker(value: &str) -> Result<String, MagnetError> {
    if value.is_empty() || value.len() > MAX_TRACKER_URL_BYTES {
        return Err(MagnetError::InvalidTracker);
    }
    let parsed = Url::parse(value).map_err(|_| MagnetError::InvalidTracker)?;
    match parsed.scheme() {
        "http" | "https" => {}
        "udp" => {
            if parsed.port().is_none() {
                return Err(MagnetError::InvalidTracker);
            }
        }
        _ => return Err(MagnetError::InvalidTracker),
    }
    if parsed.host().is_none() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(MagnetError::InvalidTracker);
    }
    let normalized = parsed.to_string();
    // Canonicalization can expand the URL (for example spaces decoded from
    // `+` become `%20`), so the stored normalized form must also fit the cap;
    // otherwise re-parsing the canonical magnet URI would reject it.
    if normalized.len() > MAX_TRACKER_URL_BYTES {
        return Err(MagnetError::InvalidTracker);
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{
        MAX_MAGNET_BYTES, MAX_MAGNET_TRACKERS, MAX_TRACKER_URL_BYTES, MagnetError, MagnetLink,
    };
    use crate::ids::{InfoHash, InfoHashError};

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn parses_hex_hash_with_name_and_trackers() {
        let uri = format!(
            "magnet:?xt=urn:btih:{HASH}&dn=Debian+ISO&tr=http%3A%2F%2Ftracker.example%3A6969%2Fannounce&tr=udp%3A%2F%2Ftracker.example%3A6969"
        );
        let link = MagnetLink::parse(&uri).expect("valid magnet");
        assert_eq!(link.info_hash().to_hex(), HASH);
        assert_eq!(link.display_name(), Some("Debian ISO"));
        assert_eq!(
            link.trackers(),
            [
                "http://tracker.example:6969/announce",
                "udp://tracker.example:6969"
            ]
        );
    }

    #[test]
    fn parses_base32_hash_and_uppercase_scheme() {
        let uri = format!("MAGNET:?xt=urn:btih:{}", "A".repeat(32));
        let link = MagnetLink::parse(&uri).expect("valid base32 magnet");
        assert_eq!(link.info_hash().into_bytes(), [0u8; 20]);
        assert_eq!(link.display_name(), None);
        assert_eq!(link.trackers().len(), 0);
    }

    #[test]
    fn deduplicates_trackers_and_ignores_unknown_parameters() {
        let uri = format!(
            "magnet:?xt=urn:btih:{HASH}&tr=http://tracker.example/announce&tr=http://tracker.example/announce&xl=1234&so=0-1"
        );
        let link = MagnetLink::parse(&uri).expect("valid magnet");
        assert_eq!(link.trackers(), ["http://tracker.example/announce"]);
    }

    #[test]
    fn round_trips_through_canonical_uri() {
        let link = MagnetLink::parse(&format!(
            "magnet:?xt=urn:btih:{HASH}&dn=My+File&tr=https://tracker.example/announce"
        ))
        .expect("valid magnet");
        let canonical = link.to_uri();
        assert_eq!(
            canonical,
            format!(
                "magnet:?xt=urn%3Abtih%3A{HASH}&dn=My+File&tr=https%3A%2F%2Ftracker.example%2Fannounce"
            )
        );
        let reparsed = MagnetLink::parse(&canonical).expect("canonical magnet parses");
        assert_eq!(reparsed, link);
        assert_eq!(canonical, link.to_string());
    }

    #[test]
    fn rejects_malformed_and_unsafe_inputs() {
        assert_eq!(MagnetLink::parse(""), Err(MagnetError::Empty));
        assert_eq!(
            MagnetLink::parse("http://example.com"),
            Err(MagnetError::NotMagnet)
        );
        assert_eq!(MagnetLink::parse("magnet:"), Err(MagnetError::NotMagnet));
        assert_eq!(
            MagnetLink::parse(&format!("magnet:?xt=urn:btih:{HASH}#frag")),
            Err(MagnetError::MalformedQuery)
        );
        assert_eq!(
            MagnetLink::parse(&format!("magnet:?xt=urn:btih:{HASH} ")),
            Err(MagnetError::MalformedQuery)
        );
        assert_eq!(
            MagnetLink::parse("magnet:?dn=name"),
            Err(MagnetError::MissingInfoHash)
        );
        let long = format!(
            "magnet:?xt=urn:btih:{HASH}&dn={}",
            "a".repeat(MAX_MAGNET_BYTES)
        );
        assert_eq!(
            MagnetLink::parse(&long),
            Err(MagnetError::TooLong {
                max: MAX_MAGNET_BYTES
            })
        );
    }

    #[test]
    fn rejects_bad_xt_parameters() {
        assert_eq!(
            MagnetLink::parse("magnet:?xt=urn:btih:xyz"),
            Err(MagnetError::InvalidInfoHash(InfoHashError::InvalidLength))
        );
        assert_eq!(
            MagnetLink::parse("magnet:?xt=urn:btih"),
            Err(MagnetError::UnsupportedXtScheme)
        );
        assert_eq!(
            MagnetLink::parse("magnet:?xt=urn:sha1:0123456789abcdef0123456789abcdef01234567"),
            Err(MagnetError::UnsupportedXtScheme)
        );
        assert_eq!(
            MagnetLink::parse(
                "magnet:?xt=urn:btmh:1220aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            ),
            Err(MagnetError::UnsupportedV2Hash)
        );
        assert_eq!(
            MagnetLink::parse(&format!("magnet:?xt=urn:btih:{HASH}&xt=urn:btih:{HASH}")),
            Err(MagnetError::DuplicateInfoHash)
        );
    }

    #[test]
    fn rejects_bad_names_and_trackers() {
        assert_eq!(
            MagnetLink::parse(&format!("magnet:?xt=urn:btih:{HASH}&dn=")),
            Err(MagnetError::InvalidDisplayName)
        );
        assert_eq!(
            MagnetLink::parse(&format!("magnet:?xt=urn:btih:{HASH}&dn=a%00b")),
            Err(MagnetError::InvalidDisplayName)
        );
        assert_eq!(
            MagnetLink::parse(&format!("magnet:?xt=urn:btih:{HASH}&dn=first&dn=second")),
            Err(MagnetError::DuplicateDisplayName)
        );
        assert_eq!(
            MagnetLink::parse(&format!(
                "magnet:?xt=urn:btih:{HASH}&tr=javascript%3Aalert(1)"
            )),
            Err(MagnetError::InvalidTracker)
        );
        assert_eq!(
            MagnetLink::parse(&format!(
                "magnet:?xt=urn:btih:{HASH}&tr=http%3A%2F%2Fuser%3Apass%40tracker.example%2Fa"
            )),
            Err(MagnetError::InvalidTracker)
        );
        assert_eq!(
            MagnetLink::parse(&format!(
                "magnet:?xt=urn:btih:{HASH}&tr=udp%3A%2F%2Ftracker.example"
            )),
            Err(MagnetError::InvalidTracker)
        );
        assert_eq!(
            MagnetLink::parse(&format!(
                "magnet:?xt=urn:btih:{HASH}&tr=file%3A%2F%2F%2Fetc%2Fpasswd"
            )),
            Err(MagnetError::InvalidTracker)
        );
    }

    #[test]
    fn rejects_tracker_whose_normalized_url_exceeds_cap() {
        let base = "http://tracker.example/";
        let uri = format!(
            "magnet:?xt=urn:btih:{HASH}&tr={base}{}x",
            "+".repeat(MAX_TRACKER_URL_BYTES - base.len() - 1)
        );
        assert_eq!(MagnetLink::parse(&uri), Err(MagnetError::InvalidTracker));
    }

    #[test]
    fn rejects_more_than_the_tracker_cap() {
        use std::fmt::Write as _;
        let trackers = (0..=MAX_MAGNET_TRACKERS).fold(String::new(), |mut acc, index| {
            let _ = write!(acc, "&tr=http%3A%2F%2Ftracker{index}.example%2Fannounce");
            acc
        });
        let uri = format!("magnet:?xt=urn:btih:{HASH}{trackers}");
        assert_eq!(
            MagnetLink::parse(&uri),
            Err(MagnetError::TooManyTrackers {
                max: MAX_MAGNET_TRACKERS
            })
        );
    }

    fn safe_text() -> impl Strategy<Value = String> {
        "[A-Za-z0-9 ._-]{1,64}"
    }

    fn tracker_strategy() -> impl Strategy<Value = String> {
        "[a-z0-9-]{1,20}".prop_map(|host| format!("http://{host}.example:6969/announce"))
    }

    proptest! {
        #[test]
        fn canonical_uri_round_trips(
            bytes in proptest::array::uniform20(any::<u8>()),
            name in proptest::option::of(safe_text()),
            trackers in proptest::collection::vec(tracker_strategy(), 0..8),
        ) {
            let mut unique_trackers: Vec<String> = Vec::new();
            for tracker in trackers {
                if !unique_trackers.contains(&tracker) {
                    unique_trackers.push(tracker);
                }
            }
            let original = MagnetLink {
                info_hash: InfoHash::from_bytes(bytes),
                display_name: name,
                trackers: unique_trackers,
            };
            let uri = original.to_uri();
            let parsed = MagnetLink::parse(&uri).map_err(|error| TestCaseError::fail(error.to_string()))?;
            prop_assert_eq!(parsed, original);
        }

        #[test]
        fn arbitrary_text_never_panics_and_never_accepts_nul(input in ".{0,256}") {
            let with_nul = format!("{input}\0");
            prop_assert!(MagnetLink::parse(&with_nul).is_err());
            let _ = MagnetLink::parse(&input);
        }
    }
}
