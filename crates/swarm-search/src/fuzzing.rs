//! Pure parser entry points exposed for the out-of-tree fuzzing workspace.
//!
//! Compiled only with the non-default `fuzzing` feature. Wrappers use fixed
//! synthetic provider origins so fuzz targets never touch the network and
//! exercise the same validation code paths as production.

use std::collections::HashSet;

use bytes::Bytes;
use swarm_domain::InfoHash;
use url::Url;

use crate::bencode::validate_torrent;
use crate::error::ProviderError;
use crate::internet_archive;
use crate::model::{
    MAX_RELEASE_BYTES, MAX_RELEASE_CATEGORIES, MAX_RESULT_ID_CHARS, MAX_SOURCE_LABEL_CHARS,
    MAX_TITLE_CHARS, ProviderId, ReleaseSource, SearchRelease, ValidatedTorrent,
};
use crate::prowlarr;
use crate::torrents_csv;
use crate::torznab;
use crate::validate::sanitize_text;

const PROWLARR_BASE: &str = "https://prowlarr.invalid/";
const TORZNAB_BASE: &str = "https://torznab.invalid/";
const ARCHIVE_BASE: &str = "https://archive.org/";

/// Parses and validates a Prowlarr search response body.
///
/// The configured origin is a fixed synthetic HTTPS host so same-origin result
/// validation behaves exactly as in production.
pub fn parse_prowlarr_search(body: &[u8]) -> Result<Vec<SearchRelease>, ProviderError> {
    let Some(base) = Url::parse(PROWLARR_BASE).ok() else {
        return Ok(Vec::new());
    };
    prowlarr::parse_search_body(&base, body)
}

/// Parses and validates a Torznab `t=search` XML response body.
pub fn parse_torznab_search(body: &[u8], limit: u32) -> Result<Vec<SearchRelease>, ProviderError> {
    let Some(base) = Url::parse(TORZNAB_BASE).ok() else {
        return Ok(Vec::new());
    };
    torznab::parse_search_body(&base, body, limit)
}

/// Parses and validates a Torrents-CSV search response body.
pub fn parse_torrents_csv_search(
    body: &[u8],
    limit: u32,
) -> Result<Vec<SearchRelease>, ProviderError> {
    torrents_csv::parse_search_body(body, limit)
}

/// Parses and validates an Internet Archive search response body.
pub fn parse_internet_archive_search(
    body: &[u8],
    rows: u32,
) -> Result<Vec<SearchRelease>, ProviderError> {
    let Some(base) = Url::parse(ARCHIVE_BASE).ok() else {
        return Ok(Vec::new());
    };
    internet_archive::parse_search_body(&base, body, rows)
}

/// Validates downloaded `.torrent` bytes and computes their v1 info hash.
///
/// Mirrors the `validate_torrent` wrapper used on provider download paths.
pub fn validate_torrent_bytes(
    bytes: &[u8],
    expected: Option<InfoHash>,
) -> Option<ValidatedTorrent> {
    validate_torrent(Bytes::copy_from_slice(bytes), expected).ok()
}

/// Returns whether a validated release obeys every provider-independent and
/// provider-specific invariants the search pipeline promises downstream.
pub fn release_invariants_hold(release: &SearchRelease) -> bool {
    let expected_prefix = match release.provider {
        ProviderId::Prowlarr => "prowlarr-",
        ProviderId::Torznab => "torznab-",
        ProviderId::TorrentsCsv => "tcsv-",
        ProviderId::InternetArchive => "ia-",
    };
    if !release.result_id.starts_with(expected_prefix)
        || release.result_id.chars().count() > MAX_RESULT_ID_CHARS
        || sanitize_text(&release.result_id, MAX_RESULT_ID_CHARS).as_deref()
            != Some(release.result_id.as_str())
    {
        return false;
    }
    if release.title.is_empty()
        || release.title.chars().count() > MAX_TITLE_CHARS
        || sanitize_text(&release.title, MAX_TITLE_CHARS).as_deref() != Some(release.title.as_str())
    {
        return false;
    }
    if let Some(label) = &release.source_label
        && (label.is_empty()
            || label.chars().count() > MAX_SOURCE_LABEL_CHARS
            || sanitize_text(label, MAX_SOURCE_LABEL_CHARS).as_deref() != Some(label.as_str()))
    {
        return false;
    }
    if release
        .size_bytes
        .is_some_and(|size| size > MAX_RELEASE_BYTES)
    {
        return false;
    }
    if release.category_ids.len() > MAX_RELEASE_CATEGORIES {
        return false;
    }
    let mut categories = HashSet::new();
    if release
        .category_ids
        .iter()
        .any(|id| *id <= 0 || !categories.insert(*id))
    {
        return false;
    }
    match (release.provider, &release.source) {
        (
            ProviderId::Prowlarr | ProviderId::Torznab | ProviderId::TorrentsCsv,
            ReleaseSource::Magnet(link),
        ) => release.info_hash == Some(link.info_hash()),
        (ProviderId::Prowlarr, ReleaseSource::ProwlarrProxy(url))
        | (ProviderId::Torznab | ProviderId::InternetArchive, ReleaseSource::TorrentUrl(url)) => {
            source_url_invariants(release.provider, url)
        }
        _ => false,
    }
}

fn source_url_invariants(provider: ProviderId, url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    match provider {
        ProviderId::Prowlarr => !url
            .query_pairs()
            .any(|(key, _)| key.eq_ignore_ascii_case("apikey")),
        ProviderId::Torznab => !url.query_pairs().any(|(key, _)| {
            ["apikey", "passkey", "password"]
                .iter()
                .any(|secret| key.eq_ignore_ascii_case(secret))
        }),
        ProviderId::InternetArchive => {
            url.query().is_none()
                && url.path().starts_with("/download/")
                && url.path().ends_with("_archive.torrent")
        }
        ProviderId::TorrentsCsv => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SearchRelease;

    fn magnet_release() -> SearchRelease {
        let link = swarm_domain::MagnetLink::parse(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Example",
        )
        .expect("magnet");
        SearchRelease {
            provider: ProviderId::Torznab,
            result_id: "torznab-0".to_owned(),
            title: "Example".to_owned(),
            info_hash: Some(link.info_hash()),
            size_bytes: Some(1024),
            seeders: Some(2),
            leechers: Some(1),
            category_ids: vec![2000],
            source_label: Some("Torznab".to_owned()),
            published_unix_secs: None,
            source: ReleaseSource::Magnet(link),
        }
    }

    #[test]
    fn provider_wrappers_accept_valid_bodies_and_reject_malformed_ones() {
        let prowlarr = br#"[{"title":"Valid","protocol":"torrent","downloadUrl":"https://prowlarr.invalid/download/1"}]"#;
        let releases = parse_prowlarr_search(prowlarr).expect("prowlarr");
        assert_eq!(releases.len(), 1);
        let first = releases.first().expect("prowlarr release");
        assert!(release_invariants_hold(first));
        assert!(parse_prowlarr_search(b"not-json").is_err());

        let torznab = br#"<rss version="2.0"><channel><item><title>Valid</title><enclosure url="https://torznab.invalid/download/1.torrent" length="10" type="application/x-bittorrent" /></item></channel></rss>"#;
        let releases = parse_torznab_search(torznab, 10).expect("torznab");
        assert_eq!(releases.len(), 1);
        let first = releases.first().expect("torznab release");
        assert!(release_invariants_hold(first));
        assert!(parse_torznab_search(b"<rss><channel>", 10).is_err());

        let csv = br#"{"torrents":[{"infohash":"1111111111111111111111111111111111111111","name":"Valid","size_bytes":10}],"next":null}"#;
        let releases = parse_torrents_csv_search(csv, 10).expect("csv");
        assert_eq!(releases.len(), 1);
        let first = releases.first().expect("csv release");
        assert!(release_invariants_hold(first));
        assert!(parse_torrents_csv_search(b"[]", 10).is_err());

        let archive = br#"{"response":{"docs":[{"identifier":"valid-item","title":"Valid","item_size":10}]}}"#;
        let releases = parse_internet_archive_search(archive, 10).expect("archive");
        assert_eq!(releases.len(), 1);
        let first = releases.first().expect("archive release");
        assert!(release_invariants_hold(first));
        assert!(parse_internet_archive_search(b"{}", 10).is_err());
    }

    #[test]
    fn torrent_wrapper_rejects_malformed_bytes() {
        assert!(validate_torrent_bytes(b"not-bencode", None).is_none());
        assert!(validate_torrent_bytes(&[], None).is_none());
    }

    #[test]
    fn invariants_reject_corrupted_release_fields() {
        let release = magnet_release();
        assert!(release_invariants_hold(&release));

        let mut bad_prefix = magnet_release();
        bad_prefix.result_id = "other-0".to_owned();
        assert!(!release_invariants_hold(&bad_prefix));

        let mut bad_title = magnet_release();
        bad_title.title = "  leading space".to_owned();
        assert!(!release_invariants_hold(&bad_title));

        let mut bad_categories = magnet_release();
        bad_categories.category_ids = vec![1, 1];
        assert!(!release_invariants_hold(&bad_categories));

        let mut bad_hash = magnet_release();
        bad_hash.info_hash = None;
        assert!(!release_invariants_hold(&bad_hash));

        let mut bad_size = magnet_release();
        bad_size.size_bytes = Some(MAX_RELEASE_BYTES.saturating_add(1));
        assert!(!release_invariants_hold(&bad_size));

        let mut wrong_provider = magnet_release();
        wrong_provider.provider = ProviderId::Prowlarr;
        assert!(!release_invariants_hold(&wrong_provider));
    }
}
