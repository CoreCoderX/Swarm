//! Built-in keyless Torrents-CSV provider.
//!
//! Calls only the fixed public HTTP API (`https://torrents-csv.com/service/search`),
//! normalizes queries per ADR-0014, follows bounded cursor pagination and
//! constructs validated magnets from returned info hashes. No third-party
//! server code is linked or copied.

use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use swarm_domain::MagnetLink;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::error::{ProviderError, ProviderErrorKind};
use crate::model::{
    MAX_PROVIDER_RESPONSE_BYTES, ProviderCapabilities, ProviderId, ProviderSearchRequest,
    ProviderSearchResult, ReleaseSource, SearchDownload, SearchProvider, SearchRelease,
};
use crate::transport::{
    SearchNetwork, TransportFailure, UrlPolicy, build_client, ensure_url_allowed, execute,
    log_outcome,
};
use crate::validate::{
    clamp_count, parse_optional_info_hash, parse_optional_size_i64, sanitize_text, validate_query,
};

/// Fixed public base URL of the Torrents-CSV service.
pub const TORRENTS_CSV_BASE_URL: &str = "https://torrents-csv.com";

const SEARCH_PATH: &str = "/service/search";
const MAX_PAGES: usize = 4;
const PAGE_SIZE: u32 = 100;
const MAX_QUERY_LIMIT: u32 = 200;
const SEARCH_TIMEOUT: Duration = Duration::from_secs(20);
const DEFAULT_RETRY_DELAY: Duration = Duration::from_millis(250);

/// Normalizes a Torrents-CSV query: trim, replace `:` and `&` with spaces,
/// collapse all Unicode whitespace to single ASCII spaces. Returns `None` when
/// fewer than three characters remain.
#[must_use]
pub fn normalize_query(raw: &str) -> Option<String> {
    let replaced: String = raw
        .chars()
        .map(|ch| if matches!(ch, ':' | '&') { ' ' } else { ch })
        .collect();
    let normalized = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() < 3 {
        None
    } else {
        Some(normalized)
    }
}

#[derive(Debug, Deserialize)]
struct RawResponse {
    torrents: Vec<serde_json::Value>,
    #[serde(default)]
    next: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawItem {
    #[serde(default)]
    infohash: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    size_bytes: Option<i64>,
    #[serde(default)]
    created_unix: Option<i64>,
    #[serde(default)]
    seeders: Option<i64>,
    #[serde(default)]
    leechers: Option<i64>,
}

/// Torrents-CSV search provider.
pub struct TorrentsCsvProvider {
    base: Url,
    client: reqwest::Client,
    policy: UrlPolicy,
    allow_private_for_tests: bool,
    retry_delay: Duration,
}

impl TorrentsCsvProvider {
    /// Creates the production provider against the fixed public service.
    pub fn new(network: &SearchNetwork) -> Result<Self, ProviderError> {
        let base = Url::parse(TORRENTS_CSV_BASE_URL)
            .map_err(|_| ProviderError::new(ProviderErrorKind::Unavailable, "network_policy"))?;
        Self::build(base, network, false, DEFAULT_RETRY_DELAY)
    }

    /// Creates a provider against a loopback test base URL. Available only
    /// with the non-default `testing` feature or in unit tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn for_test_base(base: Url, network: &SearchNetwork) -> Result<Self, ProviderError> {
        Self::build(base, network, true, Duration::from_millis(1))
    }

    fn build(
        base: Url,
        network: &SearchNetwork,
        allow_private_for_tests: bool,
        retry_delay: Duration,
    ) -> Result<Self, ProviderError> {
        let policy = UrlPolicy::Public;
        let client = build_client(network, &policy, allow_private_for_tests)?;
        Ok(Self {
            base,
            client,
            policy,
            allow_private_for_tests,
            retry_delay,
        })
    }

    fn search_url(&self, normalized: &str, after: Option<u64>) -> Result<Url, ProviderError> {
        let mut url = self.base.clone();
        url.set_path(SEARCH_PATH);
        url.set_fragment(None);
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("q", normalized);
            pairs.append_pair("size", &PAGE_SIZE.to_string());
            if let Some(after) = after {
                pairs.append_pair("after", &after.to_string());
            }
        }
        ensure_url_allowed(&self.policy, &url, self.allow_private_for_tests)?;
        Ok(url)
    }

    async fn fetch_page(
        &self,
        normalized: &str,
        after: Option<u64>,
        cancel: &CancellationToken,
    ) -> Result<RawResponse, ProviderError> {
        let url = self.search_url(normalized, after)?;
        let mut attempt = 0_u8;
        loop {
            let request = self.client.get(url.clone());
            let outcome =
                execute(request, MAX_PROVIDER_RESPONSE_BYTES, SEARCH_TIMEOUT, cancel).await;
            match outcome {
                Ok(response) => match response.status {
                    200 => {
                        if !response.has_json_content_type() {
                            return Err(ProviderError::new(
                                ProviderErrorKind::Failed,
                                "invalid_content_type",
                            ));
                        }
                        return decode_page(&response.body);
                    }
                    400 => {
                        return Err(ProviderError::new(
                            ProviderErrorKind::InvalidQuery,
                            "provider_rejected_query",
                        ));
                    }
                    429 | 503 => {
                        return Err(ProviderError::rate_limited(
                            "rate_limited",
                            response.retry_after_secs,
                        ));
                    }
                    500..=599 | 408 => {
                        if attempt == 0 {
                            attempt = 1;
                            if sleep_cancellable(self.retry_delay, cancel).await.is_err() {
                                return Err(TransportFailure::Cancelled.into_provider());
                            }
                            continue;
                        }
                        return Err(ProviderError::new(
                            ProviderErrorKind::Unavailable,
                            "server_error",
                        ));
                    }
                    _ => {
                        return Err(ProviderError::new(ProviderErrorKind::Failed, "http_status"));
                    }
                },
                Err(TransportFailure::Timeout) if attempt == 0 => {
                    attempt = 1;
                    if sleep_cancellable(self.retry_delay, cancel).await.is_err() {
                        return Err(TransportFailure::Cancelled.into_provider());
                    }
                }
                Err(failure) => return Err(failure.into_provider()),
            }
        }
    }
}

fn decode_page(body: &[u8]) -> Result<RawResponse, ProviderError> {
    serde_json::from_slice::<RawResponse>(body)
        .map_err(|_| ProviderError::new(ProviderErrorKind::Failed, "invalid_response"))
}

fn collect_page(
    response: RawResponse,
    start_index: usize,
    limit: usize,
) -> (Vec<SearchRelease>, Option<u64>) {
    let RawResponse { torrents, next } = response;
    let mut releases = Vec::new();
    for raw in torrents {
        if start_index.saturating_add(releases.len()) >= limit {
            break;
        }
        let Ok(item) = serde_json::from_value::<RawItem>(raw) else {
            continue;
        };
        let index = start_index.saturating_add(releases.len());
        if let Some(release) = validate_item(&item, index) {
            releases.push(release);
        }
    }
    (releases, next)
}

/// Parses one Torrents-CSV search response body into validated releases.
///
/// Production pagination uses [`decode_page`] and [`collect_page`] directly;
/// this single-page wrapper exists for fuzz targets and unit tests.
#[cfg(any(test, feature = "fuzzing"))]
pub(crate) fn parse_search_body(
    body: &[u8],
    limit: u32,
) -> Result<Vec<SearchRelease>, ProviderError> {
    let response = decode_page(body)?;
    let limit = usize::try_from(limit.clamp(1, MAX_QUERY_LIMIT)).unwrap_or(usize::MAX);
    let (releases, _next) = collect_page(response, 0, limit);
    Ok(releases)
}

/// Validates one Torrents-CSV item against the release bounds.
pub(crate) fn validate_item(item: &RawItem, index: usize) -> Option<SearchRelease> {
    let info_hash = parse_optional_info_hash(item.infohash.as_deref())
        .ok()
        .flatten()?;
    let title = sanitize_text(item.name.as_deref()?, crate::MAX_TITLE_CHARS)?;
    let size_bytes = parse_optional_size_i64(item.size_bytes).ok()?;
    let magnet = build_magnet(info_hash, &title)?;
    let published_unix_secs = item.created_unix.filter(|value| *value >= 0);
    Some(SearchRelease {
        provider: ProviderId::TorrentsCsv,
        result_id: format!("tcsv-{index}"),
        title,
        info_hash: Some(info_hash),
        size_bytes,
        seeders: item.seeders.and_then(clamp_count),
        leechers: item.leechers.and_then(clamp_count),
        category_ids: Vec::new(),
        source_label: Some("Torrents-CSV".to_owned()),
        published_unix_secs,
        source: ReleaseSource::Magnet(magnet),
    })
}

fn build_magnet(info_hash: swarm_domain::InfoHash, title: &str) -> Option<MagnetLink> {
    // Keep the display name well inside the magnet display-name byte cap and
    // free of characters the domain validator rejects.
    let display: String = title
        .chars()
        .filter(|ch| !ch.is_control())
        .take(200)
        .collect();
    let display = display.trim();
    let mut serializer = url::form_urlencoded::Serializer::new(String::from("magnet:?"));
    serializer.append_pair("xt", &format!("urn:btih:{}", info_hash.to_hex()));
    if !display.is_empty() {
        serializer.append_pair("dn", display);
    }
    MagnetLink::parse(&serializer.finish()).ok()
}

async fn sleep_cancellable(delay: Duration, cancel: &CancellationToken) -> Result<(), ()> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(()),
        () = tokio::time::sleep(delay) => Ok(()),
    }
}

#[async_trait]
impl SearchProvider for TorrentsCsvProvider {
    fn id(&self) -> ProviderId {
        ProviderId::TorrentsCsv
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::of(ProviderId::TorrentsCsv)
    }

    async fn search(
        &self,
        request: ProviderSearchRequest,
        cancel: &CancellationToken,
    ) -> Result<ProviderSearchResult, ProviderError> {
        let query = validate_query(&request.query)?;
        let normalized = normalize_query(&query).ok_or_else(|| {
            ProviderError::new(ProviderErrorKind::InvalidQuery, "query_too_short")
        })?;
        let limit = usize::try_from(request.limit.clamp(1, MAX_QUERY_LIMIT)).unwrap_or(usize::MAX);
        let mut releases = Vec::new();
        let mut after: Option<u64> = None;
        for _page in 0..MAX_PAGES {
            let response = self.fetch_page(&normalized, after, cancel).await?;
            let (page, next) = collect_page(response, releases.len(), limit);
            releases.extend(page);
            if releases.len() >= limit {
                break;
            }
            match next {
                Some(next) if Some(next) != after => after = Some(next),
                _ => break,
            }
        }
        log_outcome(ProviderId::TorrentsCsv, "search", "ok");
        Ok(ProviderSearchResult {
            releases,
            degraded: Vec::new(),
        })
    }

    async fn download(
        &self,
        release: &SearchRelease,
        _cancel: &CancellationToken,
    ) -> Result<SearchDownload, ProviderError> {
        match &release.source {
            ReleaseSource::Magnet(link) => Ok(SearchDownload::Magnet(link.clone())),
            _ => Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "invalid_source",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;
    use crate::test_support::{StubResponse, StubServer, fixture, test_client};

    fn provider_for(server: &StubServer) -> TorrentsCsvProvider {
        let policy = UrlPolicy::Public;
        TorrentsCsvProvider {
            base: server.url(),
            client: test_client(&policy).expect("test client"),
            policy,
            allow_private_for_tests: true,
            retry_delay: Duration::from_millis(1),
        }
    }

    fn request(query: &str, limit: u32) -> ProviderSearchRequest {
        ProviderSearchRequest {
            query: query.to_owned(),
            limit,
        }
    }

    #[test]
    fn normalization_replaces_reserved_characters_and_collapses_whitespace() {
        assert_eq!(
            normalize_query("  Mission: Impossible &  Well  ").as_deref(),
            Some("Mission Impossible Well")
        );
        assert_eq!(normalize_query("a\u{00a0}b\tc").as_deref(), Some("a b c"));
        assert_eq!(normalize_query("ab"), None);
        assert_eq!(normalize_query("a & b").as_deref(), Some("a b"));
        assert_eq!(normalize_query("a &"), None);
        assert_eq!(normalize_query("&&&"), None);
    }

    #[tokio::test]
    async fn searches_fixture_paginates_and_builds_magnets() {
        let fixture_body = fixture("search/torrents_csv_search.json");
        let first: serde_json::Value = serde_json::from_str(&fixture_body).expect("fixture JSON");
        let first_count = first
            .get("torrents")
            .and_then(serde_json::Value::as_array)
            .expect("torrents")
            .len();
        let next = first
            .get("next")
            .and_then(serde_json::Value::as_u64)
            .expect("next cursor");
        let page_two = json!({
            "torrents": [{
                "infohash": "0123456789ABCDEF0123456789ABCDEF01234567",
                "name": "Second Page Release",
                "size_bytes": 2048,
                "created_unix": 1_700_000_000,
                "seeders": 7,
                "leechers": 2
            }],
            "next": null
        })
        .to_string();
        let first_clone = fixture_body.clone();
        let page_two_clone = page_two.clone();
        let server = StubServer::start(move |request| {
            let has_after = request.query.iter().any(|(key, _)| key == "after");
            if has_after {
                StubResponse::json(200, page_two_clone.clone())
            } else {
                StubResponse::json(200, first_clone.clone())
            }
        })
        .await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let result = provider
            .search(request("ubuntu", 200), &cancel)
            .await
            .expect("search succeeds");
        assert_eq!(result.degraded.len(), 0);
        assert_eq!(result.releases.len(), first_count + 1);
        let first_release = result.releases.first().expect("first release");
        assert_eq!(first_release.provider, ProviderId::TorrentsCsv);
        assert!(first_release.info_hash.is_some());
        assert!(first_release.is_magnet());
        assert_eq!(first_release.source_label.as_deref(), Some("Torrents-CSV"));
        assert!(first_release.title.len() <= crate::MAX_TITLE_CHARS);
        let last = result.releases.last().expect("second page release");
        assert_eq!(last.title, "Second Page Release");
        assert_eq!(
            last.info_hash.expect("hash").to_hex(),
            "0123456789abcdef0123456789abcdef01234567"
        );
        assert_eq!(last.seeders, Some(7));

        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        let first_request = requests.first().expect("first request");
        let second_request = requests.get(1).expect("second request");
        assert_eq!(first_request.path, "/service/search");
        assert!(
            first_request
                .query
                .contains(&("q".to_owned(), "ubuntu".to_owned()))
        );
        assert!(
            first_request
                .query
                .contains(&("size".to_owned(), "100".to_owned()))
        );
        assert!(
            second_request
                .query
                .contains(&("after".to_owned(), next.to_string()))
        );
        assert_eq!(first_request.method, "GET");

        let download = provider
            .download(last, &cancel)
            .await
            .expect("magnet download");
        let SearchDownload::Magnet(link) = download else {
            panic!("Torrents-CSV must resolve to a magnet");
        };
        assert_eq!(link.info_hash(), last.info_hash.expect("hash"));

        server.stop().await;
    }

    #[tokio::test]
    async fn query_normalization_is_sent_to_the_service() {
        let server =
            StubServer::start(|_| StubResponse::json(200, r#"{"torrents":[],"next":null}"#)).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        provider
            .search(request("foo & bar:baz   qux", 10), &cancel)
            .await
            .expect("search");
        provider
            .search(request("ab", 10), &cancel)
            .await
            .expect_err("short query rejected");
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert!(
            requests
                .first()
                .expect("request")
                .query
                .contains(&("q".to_owned(), "foo bar baz qux".to_owned()))
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn malicious_or_malformed_items_are_dropped() {
        let body = json!({
            "torrents": [
                {"infohash": "bad", "name": "Bad hash", "size_bytes": 10},
                {"infohash": "1111111111111111111111111111111111111111", "name": "   \u{0007} ", "size_bytes": 10},
                {"infohash": "2222222222222222222222222222222222222222", "name": "Negative size", "size_bytes": -5},
                {"infohash": "3333333333333333333333333333333333333333", "name": "Huge size", "size_bytes": 9_007_199_254_740_993_i64},
                {"infohash": "4444444444444444444444444444444444444444", "name": "Negative counts", "size_bytes": 10, "seeders": -2, "leechers": -1},
                {"infohash": 42, "name": "Wrong type"},
                {"infohash": "5555555555555555555555555555555555555555", "name": "Good\u{202e} Title\n", "size_bytes": 100, "seeders": 5, "leechers": 1, "created_unix": 1_700_000_000}
            ],
            "next": null
        })
        .to_string();
        let server = StubServer::start(move |_| StubResponse::json(200, body.clone())).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let result = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect("search");
        assert_eq!(result.releases.len(), 2);
        let first = result.releases.first().expect("first release");
        let second = result.releases.get(1).expect("second release");
        assert_eq!(first.title, "Negative counts");
        assert_eq!(first.seeders, None);
        assert_eq!(second.title, "Good Title");
        assert_eq!(second.size_bytes, Some(100));
        server.stop().await;
    }

    #[tokio::test]
    async fn maps_status_codes_retries_and_cancellation() {
        // 400 -> invalid query.
        let server = StubServer::start(|_| StubResponse::json(400, "{}")).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let error = provider
            .search(request("ubuntu", 10), &cancel)
            .await
            .expect_err("400");
        assert_eq!(error.kind, ProviderErrorKind::InvalidQuery);
        assert_eq!(server.requests().len(), 1);
        server.stop().await;

        // 429 honors Retry-After without retrying.
        let server =
            StubServer::start(|_| StubResponse::json(429, "{}").header("Retry-After", "17")).await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("ubuntu", 10), &cancel)
            .await
            .expect_err("429");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited);
        assert_eq!(error.retry_after_secs, Some(17));
        assert_eq!(server.requests().len(), 1);
        server.stop().await;

        // 503 is also a rate-limit signal.
        let server = StubServer::start(|_| StubResponse::json(503, "{}")).await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("ubuntu", 10), &cancel)
            .await
            .expect_err("503");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited);
        server.stop().await;

        // One bounded retry for 500 then success.
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter_clone = Arc::clone(&counter);
        let server = StubServer::start(move |_| {
            if counter_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                StubResponse::json(500, "{}")
            } else {
                StubResponse::json(200, r#"{"torrents":[],"next":null}"#)
            }
        })
        .await;
        let provider = provider_for(&server);
        let result = provider
            .search(request("ubuntu", 10), &cancel)
            .await
            .expect("retry succeeds");
        assert_eq!(result.releases.len(), 0);
        assert_eq!(server.requests().len(), 2);
        server.stop().await;

        // Two 500s exhaust the single retry.
        let server = StubServer::start(|_| StubResponse::json(500, "{}")).await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("ubuntu", 10), &cancel)
            .await
            .expect_err("500 twice");
        assert_eq!(error.kind, ProviderErrorKind::Unavailable);
        assert_eq!(server.requests().len(), 2);
        server.stop().await;

        // Cancellation aborts a slow request.
        let server = StubServer::start(|_| {
            StubResponse::json(200, r#"{"torrents":[],"next":null}"#)
                .delayed(Duration::from_secs(5))
        })
        .await;
        let provider = Arc::new(provider_for(&server));
        let cancel = CancellationToken::new();
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            cancel_clone.cancel();
        });
        let error = provider
            .search(request("ubuntu", 10), &cancel)
            .await
            .expect_err("cancelled");
        assert_eq!(error.reason, "cancelled");
        server.stop().await;
    }

    #[tokio::test]
    async fn rejects_malformed_oversized_and_oversized_field_input() {
        let oversized = "a".repeat(MAX_PROVIDER_RESPONSE_BYTES.saturating_add(1));
        let server = StubServer::start(move |_| StubResponse::json(200, oversized.clone())).await;
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let error = provider
            .search(request("legal", 10), &cancel)
            .await
            .expect_err("oversized body");
        assert_eq!(error.reason, "response_too_large");
        server.stop().await;

        let error = parse_search_body(b"not-json", 10).expect_err("malformed json");
        assert_eq!(error.reason, "invalid_response");

        let long_title = "T".repeat(crate::MAX_TITLE_CHARS.saturating_add(200));
        let body = serde_json::json!({
            "torrents": [
                {
                    "infohash": "1111111111111111111111111111111111111111",
                    "name": long_title,
                    "size_bytes": 10
                },
                {
                    "infohash": "2222222222222222222222222222222222222222",
                    "name": "Second",
                    "size_bytes": 10
                }
            ],
            "next": null
        });
        let releases =
            parse_search_body(body.to_string().as_bytes(), 1).expect("parse capped page");
        assert_eq!(releases.len(), 1);
        assert_eq!(
            releases.first().expect("release").title.chars().count(),
            crate::MAX_TITLE_CHARS
        );
    }
}
