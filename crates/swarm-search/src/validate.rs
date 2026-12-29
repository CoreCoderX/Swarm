//! Shared untrusted-input validation and normalization helpers.

use swarm_domain::InfoHash;
use url::Url;

use crate::error::{ProviderError, ProviderErrorKind, SearchConfigError};
use crate::model::{MAX_QUERY_CHARS, MAX_RELEASE_BYTES};

/// Maximum accepted length of a configured provider URL in bytes.
pub const MAX_PROVIDER_URL_BYTES: usize = 2_048;

/// Validates and returns the trimmed user query before provider rules run.
///
/// Rejects empty queries, control characters and queries longer than 128
/// characters.
pub fn validate_query(raw: &str) -> Result<String, ProviderError> {
    if raw.chars().any(char::is_control) {
        return Err(ProviderError::new(
            ProviderErrorKind::InvalidQuery,
            "control_character",
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProviderError::new(ProviderErrorKind::InvalidQuery, "empty"));
    }
    if trimmed.chars().count() > MAX_QUERY_CHARS {
        return Err(ProviderError::new(
            ProviderErrorKind::InvalidQuery,
            "too_long",
        ));
    }
    Ok(trimmed.to_owned())
}

/// Removes control characters and bidirectional override controls, trims, and
/// caps the text to `max_chars` Unicode scalar values.
///
/// Returns `None` when nothing remains. Display text is never interpreted as
/// markup; this only normalizes untrusted provider strings.
#[must_use]
pub fn sanitize_text(raw: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_control() && !is_bidi_control(*ch))
        .take(max_chars)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

/// Validates a configured Prowlarr/Torznab base URL.
///
/// The URL must be `http(s)` with a host, must not contain userinfo, a query
/// string, a fragment, control characters, or surrounding whitespace, and is
/// capped at 2,048 bytes.
pub fn validate_provider_url(field: &'static str, raw: &str) -> Result<Url, SearchConfigError> {
    if raw.is_empty() {
        return Err(SearchConfigError {
            field,
            rule: "empty",
        });
    }
    if raw.len() > MAX_PROVIDER_URL_BYTES {
        return Err(SearchConfigError {
            field,
            rule: "too_long",
        });
    }
    if raw.chars().any(char::is_control) || raw.trim() != raw {
        return Err(SearchConfigError {
            field,
            rule: "whitespace",
        });
    }
    let url = Url::parse(raw).map_err(|_| SearchConfigError {
        field,
        rule: "invalid",
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(SearchConfigError {
            field,
            rule: "scheme",
        });
    }
    if url.host().is_none() {
        return Err(SearchConfigError {
            field,
            rule: "host",
        });
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SearchConfigError {
            field,
            rule: "credentials",
        });
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(SearchConfigError {
            field,
            rule: "query_or_fragment",
        });
    }
    Ok(url)
}

/// Returns whether two URLs share scheme, host and effective port.
#[must_use]
pub fn same_origin(left: &Url, right: &Url) -> bool {
    left.scheme().eq_ignore_ascii_case(right.scheme())
        && left
            .host_str()
            .zip(right.host_str())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        && left.port_or_known_default() == right.port_or_known_default()
}

/// Parses an optional validated v1 info hash.
///
/// `None` means the provider omitted the hash. `Some(Err(()))` means a hash was
/// present but invalid, and the caller must drop the result.
pub fn parse_optional_info_hash(raw: Option<&str>) -> Result<Option<InfoHash>, ()> {
    let Some(value) = raw else {
        return Ok(None);
    };
    if value.is_empty() {
        return Ok(None);
    }
    value.parse::<InfoHash>().map(Some).map_err(|_| ())
}

/// Validates a required size integer against the release bound.
///
/// Negative or oversized values are rejected.
pub fn parse_size_i64(value: i64) -> Result<u64, ()> {
    let size = u64::try_from(value).map_err(|_| ())?;
    if size > MAX_RELEASE_BYTES {
        return Err(());
    }
    Ok(size)
}

/// Validates an optional size integer against the release bound.
pub fn parse_optional_size_i64(value: Option<i64>) -> Result<Option<u64>, ()> {
    value.map(parse_size_i64).transpose()
}

/// Validates an unsigned optional size against the release bound.
pub fn parse_optional_size_u64(value: Option<u64>) -> Result<Option<u64>, ()> {
    match value {
        Some(size) if size > MAX_RELEASE_BYTES => Err(()),
        other => Ok(other),
    }
}

/// Clamps a signed count to a non-negative `u32`; negative values are ignored.
#[must_use]
pub fn clamp_count(value: i64) -> Option<u32> {
    if value < 0 {
        None
    } else {
        Some(u32::try_from(value).unwrap_or(u32::MAX))
    }
}

/// Parses an RFC 3339 timestamp into Unix seconds.
#[must_use]
pub fn parse_rfc3339_unix(value: &str) -> Option<i64> {
    value
        .parse::<jiff::Timestamp>()
        .ok()
        .map(jiff::Timestamp::as_second)
}

/// Parses an RFC 2822 timestamp (used by Torznab `pubDate`) into Unix seconds.
#[must_use]
pub fn parse_rfc2822_unix(value: &str) -> Option<i64> {
    jiff::fmt::rfc2822::parse(value)
        .ok()
        .map(|zoned| zoned.timestamp().as_second())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_validation_rejects_empty_control_and_long_queries() {
        assert_eq!(validate_query("  linux  ").expect("trimmed"), "linux");
        assert_eq!(validate_query("   ").expect_err("empty").reason, "empty");
        assert_eq!(
            validate_query("bad\nquery").expect_err("control").reason,
            "control_character"
        );
        let long = "a".repeat(MAX_QUERY_CHARS + 1);
        assert_eq!(validate_query(&long).expect_err("long").reason, "too_long");
        assert!(validate_query(&"a".repeat(MAX_QUERY_CHARS)).is_ok());
    }

    #[test]
    fn text_sanitization_strips_controls_and_bidi_overrides_and_caps_length() {
        assert_eq!(
            sanitize_text("  Safe\u{0007}\u{202e}Title\n ", 512).as_deref(),
            Some("SafeTitle")
        );
        assert_eq!(sanitize_text(" \n\t ", 512), None);
        let long = "x".repeat(MAX_QUERY_CHARS);
        assert_eq!(
            sanitize_text(&long, 10).map(|s| s.chars().count()),
            Some(10)
        );
    }

    #[test]
    fn provider_url_validation_is_strict() {
        assert_eq!(
            validate_provider_url("prowlarr_url", "http://127.0.0.1:9696")
                .expect("loopback user-run URL is allowed")
                .host_str(),
            Some("127.0.0.1")
        );
        for (raw, rule) in [
            ("", "empty"),
            ("ftp://host/x", "scheme"),
            ("https://user:pass@host/x", "credentials"),
            ("https://host/x?apikey=secret", "query_or_fragment"),
            ("https://host/x#frag", "query_or_fragment"),
            (" https://host/x", "whitespace"),
            ("not a url", "invalid"),
        ] {
            assert_eq!(
                validate_provider_url("prowlarr_url", raw)
                    .expect_err("rejected")
                    .rule,
                rule,
                "{raw}"
            );
        }
    }

    #[test]
    fn hashes_sizes_counts_and_origins_are_validated() {
        let hex = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            parse_optional_info_hash(Some(hex))
                .expect("valid")
                .expect("present")
                .to_hex(),
            hex
        );
        assert_eq!(parse_optional_info_hash(None), Ok(None));
        assert_eq!(parse_optional_info_hash(Some("not-a-hash")), Err(()));
        assert_eq!(parse_size_i64(10), Ok(10));
        assert_eq!(parse_size_i64(-1), Err(()));
        assert_eq!(parse_optional_size_i64(Some(0)), Ok(Some(0)));
        assert_eq!(clamp_count(-3), None);
        assert_eq!(clamp_count(42), Some(42));
        let a = Url::parse("http://example.com:80/x").expect("url");
        let b = Url::parse("http://example.com/y").expect("url");
        let c = Url::parse("http://example.com:8080/y").expect("url");
        assert!(same_origin(&a, &b));
        assert!(!same_origin(&a, &c));
        assert_eq!(
            parse_rfc3339_unix("2026-12-26T12:00:00Z"),
            Some(1_798_286_400)
        );
        assert!(parse_rfc2822_unix("Sat, 26 Dec 2026 12:00:00 GMT").is_some());
    }
}
