//! Built-in keyless Internet Archive provider.
//!
//! Searches `advancedsearch.php` with a Lucene-escaped query and bounded
//! `rows`/`page`, validates item identifiers and untrusted fields, constructs
//! the same-origin `.torrent` download URL and fetches/validates that torrent
//! on explicit user download. One in-flight request is allowed at a time and
//! HTTP 429 is surfaced with its `Retry-After` delay.

use std::collections::HashSet;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::bencode::{TorrentValidationError, validate_torrent};
use crate::error::{ProviderError, ProviderErrorKind};
use crate::model::{
    MAX_PROVIDER_RESPONSE_BYTES, MAX_TORRENT_BYTES, ProviderCapabilities, ProviderId,
    ProviderSearchRequest, ProviderSearchResult, ReleaseSource, SearchDownload, SearchProvider,
    SearchRelease,
};
use crate::transport::{
    SearchNetwork, UrlPolicy, build_client, ensure_url_allowed, execute, log_outcome,
};
use crate::validate::{parse_size_i64, sanitize_text, validate_query};

/// Fixed public base URL of the Internet Archive.
pub const INTERNET_ARCHIVE_BASE_URL: &str = "https://archive.org";

const SEARCH_PATH: &str = "/advancedsearch.php";
const MAX_ROWS: u32 = 50;
const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const SEARCH_FIELDS: [&str; 5] = ["identifier", "title", "downloads", "mediatype", "item_size"];

/// Escapes Lucene query syntax characters with a backslash.
#[must_use]
pub fn escape_lucene_query(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len().saturating_add(8));
    for ch in raw.chars() {
        if matches!(
            ch,
            '+' | '-'
                | '&'
                | '|'
                | '!'
                | '('
                | ')'
                | '{'
                | '}'
                | '['
                | ']'
                | '^'
                | '"'
                | '~'
                | '*'
                | '?'
                | ':'
                | '\\'
                | '/'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

/// Validates an Internet Archive item identifier.
///
/// Identifiers are 1-100 characters of ASCII letters/digits followed by
/// letters, digits, `.`, `_` or `-`, must start alphanumerically, and must not
/// contain `..`.
#[must_use]
pub fn is_valid_identifier(identifier: &str) -> bool {
    let bytes = identifier.as_bytes();
    if bytes.is_empty() || bytes.len() > 100 || identifier.contains("..") {
        return false;
    }
    let Some((first, rest)) = bytes.split_first() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    rest.iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

#[derive(Debug, Deserialize)]
struct RawResponse {
    response: RawInner,
}

#[derive(Debug, Deserialize)]
struct RawInner {
    docs: Vec<Value>,
}

/// Internet Archive search provider.
pub struct InternetArchiveProvider {
    base: Url,
    client: reqwest::Client,
    policy: UrlPolicy,
    allow_private_for_tests: bool,
    gate: Mutex<()>,
}

impl InternetArchiveProvider {
    /// Creates the production provider against the fixed public archive.
    pub fn new(network: &SearchNetwork) -> Result<Self, ProviderError> {
        let base = Url::parse(INTERNET_ARCHIVE_BASE_URL)
            .map_err(|_| ProviderError::new(ProviderErrorKind::Unavailable, "network_policy"))?;
        Self::build(base, network, false)
    }

    /// Creates a provider against a loopback test base URL. Available only
    /// with the non-default `testing` feature or in unit tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn for_test_base(base: Url, network: &SearchNetwork) -> Result<Self, ProviderError> {
        Self::build(base, network, true)
    }

    fn build(
        base: Url,
        network: &SearchNetwork,
        allow_private_for_tests: bool,
    ) -> Result<Self, ProviderError> {
        let policy = UrlPolicy::Public;
        let client = build_client(network, &policy, allow_private_for_tests)?;
        Ok(Self {
            base,
            client,
            policy,
            allow_private_for_tests,
            gate: Mutex::new(()),
        })
    }

    fn search_url(&self, escaped_query: &str, rows: u32) -> Result<Url, ProviderError> {
        let mut url = self.base.clone();
        url.set_path(SEARCH_PATH);
        url.set_query(None);
        url.set_fragment(None);
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("q", escaped_query);
            for field in SEARCH_FIELDS {
                pairs.append_pair("fl[]", field);
            }
            pairs.append_pair("sort[]", "downloads desc");
            pairs.append_pair("rows", &rows.to_string());
            pairs.append_pair("page", "1");
            pairs.append_pair("output", "json");
        }
        ensure_url_allowed(&self.policy, &url, self.allow_private_for_tests)?;
        Ok(url)
    }

    async fn run_search(
        &self,
        request: ProviderSearchRequest,
        cancel: &CancellationToken,
    ) -> Result<ProviderSearchResult, ProviderError> {
        let query = validate_query(&request.query)?;
        let escaped = escape_lucene_query(&query);
        let rows = request.limit.clamp(1, MAX_ROWS);
        let url = self.search_url(&escaped, rows)?;
        let _guard = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return Err(ProviderError::new(ProviderErrorKind::Unavailable, "cancelled"));
            }
            guard = self.gate.lock() => guard,
        };
        let request_builder = self.client.get(url);
        let response = execute(
            request_builder,
            MAX_PROVIDER_RESPONSE_BYTES,
            SEARCH_TIMEOUT,
            cancel,
        )
        .await
        .map_err(crate::transport::TransportFailure::into_provider)?;
        match response.status {
            200 => {}
            400 => {
                return Err(ProviderError::new(
                    ProviderErrorKind::InvalidQuery,
                    "provider_rejected_query",
                ));
            }
            429 => {
                return Err(ProviderError::rate_limited(
                    "rate_limited",
                    response.retry_after_secs,
                ));
            }
            500..=599 => {
                return Err(ProviderError::new(
                    ProviderErrorKind::Unavailable,
                    "server_error",
                ));
            }
            _ => {
                return Err(ProviderError::new(ProviderErrorKind::Failed, "http_status"));
            }
        }
        if !response.has_json_content_type() {
            return Err(ProviderError::new(
                ProviderErrorKind::Failed,
                "invalid_content_type",
            ));
        }
        let releases = parse_search_body(&self.base, &response.body, rows)?;
        log_outcome(ProviderId::InternetArchive, "search", "ok");
        Ok(ProviderSearchResult {
            releases,
            degraded: Vec::new(),
        })
    }
}

/// Builds the same-origin Archive `.torrent` URL for a validated identifier.
pub(crate) fn archive_torrent_url(base: &Url, identifier: &str) -> Url {
    let mut url = base.clone();
    url.set_path(&format!(
        "/download/{identifier}/{identifier}_archive.torrent"
    ));
    url.set_query(None);
    url.set_fragment(None);
    url
}

/// Parses an Internet Archive `advancedsearch.php` JSON body into releases.
pub(crate) fn parse_search_body(
    base: &Url,
    body: &[u8],
    rows: u32,
) -> Result<Vec<SearchRelease>, ProviderError> {
    let parsed: RawResponse = serde_json::from_slice(body)
        .map_err(|_| ProviderError::new(ProviderErrorKind::Failed, "invalid_response"))?;
    let rows = rows.clamp(1, MAX_ROWS);
    let mut seen = HashSet::new();
    let mut releases = Vec::new();
    for (index, doc) in parsed.response.docs.iter().enumerate() {
        if releases.len() >= usize::try_from(rows).unwrap_or(usize::MAX) {
            break;
        }
        if let Some(release) = validate_doc(base, doc, index)
            && seen.insert(release.result_id.clone())
        {
            releases.push(release);
        }
    }
    Ok(releases)
}

/// Validates one Internet Archive search document against the release bounds.
pub(crate) fn validate_doc(base: &Url, doc: &Value, index: usize) -> Option<SearchRelease> {
    let object = doc.as_object()?;
    let identifier = object.get("identifier")?.as_str()?;
    if !is_valid_identifier(identifier) {
        return None;
    }
    let title = match object.get("title") {
        Some(Value::String(title)) => title.clone(),
        Some(Value::Array(parts)) => {
            let strings: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
            if strings.is_empty() {
                return None;
            }
            strings.join(" ")
        }
        _ => return None,
    };
    let title = sanitize_text(&title, crate::MAX_TITLE_CHARS)?;
    let size_bytes = match object.get("item_size") {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => {
            let value = number.as_i64()?;
            Some(parse_size_i64(value).ok()?)
        }
        Some(_) => return None,
    };
    let source_label = object
        .get("mediatype")
        .and_then(Value::as_str)
        .and_then(|kind| sanitize_text(kind, crate::MAX_SOURCE_LABEL_CHARS));
    let torrent_url = archive_torrent_url(base, identifier);
    Some(SearchRelease {
        provider: ProviderId::InternetArchive,
        result_id: format!("ia-{index}"),
        title,
        info_hash: None,
        size_bytes,
        seeders: None,
        leechers: None,
        category_ids: Vec::new(),
        source_label,
        published_unix_secs: None,
        source: ReleaseSource::TorrentUrl(torrent_url),
    })
}

#[async_trait]
impl SearchProvider for InternetArchiveProvider {
    fn id(&self) -> ProviderId {
        ProviderId::InternetArchive
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::of(ProviderId::InternetArchive)
    }

    async fn search(
        &self,
        request: ProviderSearchRequest,
        cancel: &CancellationToken,
    ) -> Result<ProviderSearchResult, ProviderError> {
        self.run_search(request, cancel).await
    }

    async fn download(
        &self,
        release: &SearchRelease,
        cancel: &CancellationToken,
    ) -> Result<SearchDownload, ProviderError> {
        let ReleaseSource::TorrentUrl(url) = &release.source else {
            return Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "invalid_source",
            ));
        };
        ensure_url_allowed(&self.policy, url, self.allow_private_for_tests)
            .map_err(|error| ProviderError::new(ProviderErrorKind::DownloadFailed, error.reason))?;
        let response = execute(
            self.client.get(url.clone()),
            MAX_TORRENT_BYTES.saturating_add(1),
            DOWNLOAD_TIMEOUT,
            cancel,
        )
        .await
        .map_err(crate::transport::TransportFailure::into_download)?;
        match response.status {
            200 => {}
            429 => {
                return Err(ProviderError::rate_limited(
                    "rate_limited",
                    response.retry_after_secs,
                ));
            }
            404 | 410 => {
                return Err(ProviderError::new(
                    ProviderErrorKind::DownloadFailed,
                    "not_found",
                ));
            }
            _ => {
                return Err(ProviderError::new(
                    ProviderErrorKind::DownloadFailed,
                    "http_status",
                ));
            }
        }
        if response.body.len() > MAX_TORRENT_BYTES {
            return Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "response_too_large",
            ));
        }
        if !response.has_torrent_content_type() {
            return Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "invalid_content_type",
            ));
        }
        let validated =
            validate_torrent(response.body, release.info_hash).map_err(|error| match error {
                TorrentValidationError::InfoHashMismatch => {
                    ProviderError::new(ProviderErrorKind::DownloadFailed, "info_hash_mismatch")
                }
                TorrentValidationError::Malformed
                | TorrentValidationError::MissingInfo
                | TorrentValidationError::InvalidInfo => {
                    ProviderError::new(ProviderErrorKind::DownloadFailed, "invalid_torrent")
                }
            })?;
        log_outcome(ProviderId::InternetArchive, "download", "ok");
        Ok(SearchDownload::Torrent(validated))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{StubResponse, StubServer, fixture, test_client};
    use bytes::Bytes;

    const FIXTURE_TORRENT: &[u8] = include_bytes!("../../../fixtures/prowlarr/download.torrent");

    fn provider_for(server: &StubServer) -> InternetArchiveProvider {
        let policy = UrlPolicy::Public;
        InternetArchiveProvider {
            base: server.url(),
            client: test_client(&policy).expect("test client"),
            policy,
            allow_private_for_tests: true,
            gate: Mutex::new(()),
        }
    }

    fn request(query: &str, limit: u32) -> ProviderSearchRequest {
        ProviderSearchRequest {
            query: query.to_owned(),
            limit,
        }
    }

    #[test]
    fn lucene_escaping_and_identifier_rules_are_strict() {
        let escaped = escape_lucene_query("a+b (c): \"d\" & e|f -g");
        assert_eq!(escaped, "a\\+b \\(c\\)\\: \\\"d\\\" \\& e\\|f \\-g");
        assert!(is_valid_identifier("vietnam-travel_guide.2021"));
        assert!(!is_valid_identifier(""));
        assert!(!is_valid_identifier("../escape"));
        assert!(!is_valid_identifier("bad/id"));
        assert!(!is_valid_identifier("-leading"));
        assert!(!is_valid_identifier(&"a".repeat(101)));
        assert!(is_valid_identifier(&"a".repeat(100)));
    }

    #[tokio::test]
    async fn searches_fixture_with_expected_parameters() {
        let body = fixture("search/internet_archive_search.json");
        let server = StubServer::start(move |_| StubResponse::json(200, body.clone())).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let result = provider
            .search(request("public domain", 2), &cancel)
            .await
            .expect("search");
        assert_eq!(result.releases.len(), 2);
        let first = result.releases.first().expect("first");
        assert_eq!(first.provider, ProviderId::InternetArchive);
        assert_eq!(first.title, "Archive-It Digital Collection");
        assert_eq!(first.size_bytes, Some(52_706));
        assert!(first.info_hash.is_none());
        assert!(first.seeders.is_none());
        assert!(first.leechers.is_none());
        assert!(first.fetches_torrent_bytes());
        assert_eq!(first.source_label.as_deref(), Some("collection"));

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let request = requests.first().expect("request");
        assert_eq!(request.path, "/advancedsearch.php");
        assert!(
            request
                .query
                .contains(&("q".to_owned(), "public domain".to_owned()))
        );
        assert!(request.query.contains(&("rows".to_owned(), "2".to_owned())));
        assert!(request.query.contains(&("page".to_owned(), "1".to_owned())));
        assert!(
            request
                .query
                .contains(&("output".to_owned(), "json".to_owned()))
        );
        assert!(
            request
                .query
                .contains(&("sort[]".to_owned(), "downloads desc".to_owned()))
        );
        for field in SEARCH_FIELDS {
            assert!(
                request
                    .query
                    .contains(&("fl[]".to_owned(), field.to_owned()))
            );
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn clamps_rows_and_escapes_special_characters() {
        let server =
            StubServer::start(|_| StubResponse::json(200, r#"{"response":{"docs":[]}}"#)).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        provider
            .search(request("mission: impossible (2026) + more", 500), &cancel)
            .await
            .expect("search");
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let request = requests.first().expect("request");
        assert!(
            request
                .query
                .contains(&("rows".to_owned(), "50".to_owned()))
        );
        assert!(request.query.iter().any(|(key, value)| {
            key == "q" && value == "mission\\: impossible \\(2026\\) \\+ more"
        }));
        server.stop().await;
    }

    #[tokio::test]
    async fn drops_hostile_documents_and_accepts_title_arrays() {
        let body = serde_json::json!({
            "response": {
                "docs": [
                    {"identifier": "../etc", "title": "Traversal", "item_size": 1},
                    {"identifier": "bad/id", "title": "Slash", "item_size": 1},
                    {"identifier": "good.one", "title": "  Good\u{0007} Title ", "item_size": 42, "mediatype": "texts"},
                    {"identifier": "array-title", "title": ["Line One", "Line Two"], "item_size": 7},
                    {"identifier": "negative-size", "title": "Negative", "item_size": -1},
                    {"identifier": "huge-size", "title": "Huge", "item_size": 1_i64 << 60},
                    {"identifier": "wrong-size", "title": "Wrong", "item_size": "12"},
                    {"identifier": "no-title", "item_size": 1},
                    {"identifier": "empty-title", "title": " \n ", "item_size": 1},
                    {"identifier": "missing-size", "title": "Missing Size"}
                ]
            }
        })
        .to_string();
        let server = StubServer::start(move |_| StubResponse::json(200, body.clone())).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let result = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect("search");
        let titles: Vec<&str> = result
            .releases
            .iter()
            .map(|release| release.title.as_str())
            .collect();
        assert_eq!(titles, ["Good Title", "Line One Line Two", "Missing Size"]);
        assert_eq!(
            result
                .releases
                .first()
                .expect("first release")
                .source_label
                .as_deref(),
            Some("texts")
        );
        assert_eq!(
            result.releases.get(2).expect("third release").size_bytes,
            None
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn download_fetches_validates_and_maps_rate_limits() {
        let torrent_bytes = Bytes::copy_from_slice(FIXTURE_TORRENT);
        let body = torrent_bytes.clone();
        let server = StubServer::start(move |request| {
            if request.path.ends_with("_archive.torrent") {
                StubResponse::text(200, "application/x-bittorrent", body.clone())
            } else {
                StubResponse::json(200, r#"{"response":{"docs":[]}}"#)
            }
        })
        .await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let mut release = SearchRelease {
            provider: ProviderId::InternetArchive,
            result_id: "ia-0".to_owned(),
            title: "Test".to_owned(),
            info_hash: None,
            size_bytes: None,
            seeders: None,
            leechers: None,
            category_ids: Vec::new(),
            source_label: None,
            published_unix_secs: None,
            source: ReleaseSource::TorrentUrl(archive_torrent_url(
                &provider.base,
                "vietnam-travel-guide_202101",
            )),
        };
        let download = provider
            .download(&release, &cancel)
            .await
            .expect("download");
        let SearchDownload::Torrent(validated) = download else {
            panic!("IA download must return torrent bytes");
        };
        assert_eq!(
            validated.info_hash.to_hex(),
            "e518da0db3c42d45b23fcac724077c37b2b1278b"
        );
        assert_eq!(validated.bytes, torrent_bytes);
        let requests = server.requests();
        assert_eq!(
            requests.first().expect("request").path,
            "/download/vietnam-travel-guide_202101/vietnam-travel-guide_202101_archive.torrent"
        );

        // Content type rejection.
        server.stop().await;
        let server = StubServer::start(|_| {
            StubResponse::text(200, "text/html", "<html>not a torrent</html>")
        })
        .await;
        let provider = provider_for(&server);
        release.source = ReleaseSource::TorrentUrl(archive_torrent_url(&provider.base, "item"));
        let error = provider
            .download(&release, &cancel)
            .await
            .expect_err("html rejected");
        assert_eq!(error.reason, "invalid_content_type");
        server.stop().await;

        // 429 maps to rate limited with retry-after.
        let server = StubServer::start(|_| {
            StubResponse::text(429, "text/plain", "slow down").header("Retry-After", "9")
        })
        .await;
        let provider = provider_for(&server);
        release.source = ReleaseSource::TorrentUrl(archive_torrent_url(&provider.base, "item"));
        let error = provider
            .download(&release, &cancel)
            .await
            .expect_err("rate limited");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited);
        assert_eq!(error.retry_after_secs, Some(9));
        server.stop().await;
    }

    #[tokio::test]
    async fn maps_search_429_and_invalid_json() {
        let server =
            StubServer::start(|_| StubResponse::json(429, "{}").header("Retry-After", "11")).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let error = provider
            .search(request("legal", 5), &cancel)
            .await
            .expect_err("429");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited);
        assert_eq!(error.retry_after_secs, Some(11));
        server.stop().await;

        let server = StubServer::start(|_| StubResponse::json(200, "not-json")).await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("legal", 5), &cancel)
            .await
            .expect_err("bad json");
        assert_eq!(error.reason, "invalid_response");
        server.stop().await;
    }

    #[tokio::test]
    async fn rejects_malformed_oversized_and_oversized_field_input() {
        let oversized = "a".repeat(MAX_PROVIDER_RESPONSE_BYTES.saturating_add(1));
        let server = StubServer::start(move |_| StubResponse::json(200, oversized.clone())).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let error = provider
            .search(request("legal", 5), &cancel)
            .await
            .expect_err("oversized body");
        assert_eq!(error.reason, "response_too_large");
        server.stop().await;

        let base = Url::parse("https://archive.org/").expect("base");
        let error = parse_search_body(&base, b"not-json", 5).expect_err("malformed json");
        assert_eq!(error.reason, "invalid_response");

        let long_title = "T".repeat(crate::MAX_TITLE_CHARS.saturating_add(200));
        let body = serde_json::json!({
            "response": {
                "docs": [
                    {"identifier": "oversized-title", "title": long_title, "item_size": 1},
                    {"identifier": "valid-second", "title": "Second", "item_size": 1}
                ]
            }
        });
        let releases =
            parse_search_body(&base, body.to_string().as_bytes(), 1).expect("parse capped rows");
        assert_eq!(releases.len(), 1);
        assert_eq!(
            releases.first().expect("release").title.chars().count(),
            crate::MAX_TITLE_CHARS
        );
    }
}
