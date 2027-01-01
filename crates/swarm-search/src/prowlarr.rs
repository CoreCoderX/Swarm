//! Optional user-run Prowlarr v1 client per ADR-0005.
//!
//! The client speaks only the minimal read-only subset Swarm needs: system
//! status (connection test), indexers, health, indexer status, search and the
//! proxy torrent download. Requests authenticate with the `X-Api-Key` header;
//! the key never appears in URLs, logs or errors. Downloaded proxy URLs have
//! their `apikey` query parameter stripped before storage/requests, must be
//! same-origin with the configured Prowlarr base URL, and redirects to any
//! other origin are rejected.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use reqwest::header::{HeaderMap, HeaderValue};
use serde::Deserialize;
use serde_json::{Map, Value};
use swarm_domain::{InfoHash, MagnetLink};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::bencode::{TorrentValidationError, validate_torrent};
use crate::error::{ProviderError, ProviderErrorKind, SearchConfigError};
use crate::model::{
    ApiKey, ConnectionInfo, DegradedIndexer, MAX_PROVIDER_RESPONSE_BYTES, MAX_TORRENT_BYTES,
    ProviderCapabilities, ProviderId, ProviderSearchRequest, ProviderSearchResult, ReleaseSource,
    SearchDownload, SearchProvider, SearchRelease,
};
use crate::transport::{
    RawResponse, SearchNetwork, TransportFailure, UrlPolicy, build_client, ensure_url_allowed,
    execute, log_outcome,
};
use crate::validate::{
    clamp_count, parse_optional_info_hash, parse_optional_size_i64, parse_rfc3339_unix,
    same_origin, sanitize_text, validate_provider_url, validate_query,
};

/// Header used for Prowlarr API authentication.
pub const PROWLARR_API_KEY_HEADER: &str = "X-Api-Key";
const ALL_INDEXERS_UNAVAILABLE_MESSAGE: &str =
    "Search failed due to all selected indexers are unavailable";
const ALL_INDEXERS_UNAVAILABLE_MESSAGE_ACTUAL: &str =
    "Search failed due to all selected indexers being unavailable";
const HEALTH_ALL_UNAVAILABLE_MESSAGE: &str = "All indexers are unavailable due to failures";
const API_TIMEOUT: Duration = Duration::from_secs(15);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RETRIES: u32 = 2;
const DEFAULT_RETRY_BASE: Duration = Duration::from_millis(150);
const MAX_RESULT_URL_BYTES: usize = 8_192;

/// Parsed Prowlarr `/api/v1/system/status` response.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    /// Application name (`Prowlarr`).
    #[serde(default)]
    pub app_name: String,
    /// Version string (for example `3.2.1.5871`).
    #[serde(default)]
    pub version: String,
    /// Optional instance name.
    #[serde(default)]
    pub instance_name: Option<String>,
    /// Optional runtime name.
    #[serde(default)]
    pub runtime_name: Option<String>,
    /// Optional runtime version.
    #[serde(default)]
    pub runtime_version: Option<String>,
    /// Optional configured URL base.
    #[serde(default)]
    pub url_base: Option<String>,
    /// Optional authentication mode.
    #[serde(default)]
    pub authentication: Option<String>,
}

/// Parsed Prowlarr indexer resource (minimal subset; fields values are never read).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Indexer {
    /// Indexer id.
    pub id: i64,
    /// Display name.
    #[serde(default)]
    pub name: String,
    /// Whether the indexer is enabled.
    #[serde(default)]
    pub enable: bool,
    /// Protocol (`torrent` or `usenet`).
    #[serde(default)]
    pub protocol: String,
    /// Optional privacy mode.
    #[serde(default)]
    pub privacy: Option<String>,
    /// Optional priority.
    #[serde(default)]
    pub priority: Option<i32>,
    /// Optional implementation id.
    #[serde(default)]
    pub implementation: Option<String>,
    /// Optional implementation display name.
    #[serde(default)]
    pub implementation_name: Option<String>,
    /// Optional app profile id.
    #[serde(default)]
    pub app_profile_id: Option<i64>,
    /// Whether the indexer supports search.
    #[serde(default)]
    pub supports_search: Option<bool>,
    /// Whether the indexer supports RSS.
    #[serde(default)]
    pub supports_rss: Option<bool>,
    /// Optional capabilities.
    #[serde(default)]
    pub capabilities: Option<IndexerCapabilities>,
}

/// Minimal indexer capabilities subset.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct IndexerCapabilities {
    /// Maximum page size.
    #[serde(default)]
    pub limits_max: Option<i64>,
    /// Default page size.
    #[serde(default)]
    pub limits_default: Option<i64>,
    /// Category tree.
    #[serde(default)]
    pub categories: Vec<Category>,
    /// Supported search parameters.
    #[serde(default)]
    pub search_params: Vec<String>,
    /// Supported TV search parameters.
    #[serde(default)]
    pub tv_search_params: Vec<String>,
    /// Supported movie search parameters.
    #[serde(default)]
    pub movie_search_params: Vec<String>,
    /// Whether raw search is supported.
    #[serde(default)]
    pub supports_raw_search: Option<bool>,
}

/// Minimal Prowlarr category node.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    /// Category id (standard or tracker-mapped).
    pub id: i32,
    /// Optional category name.
    #[serde(default)]
    pub name: Option<String>,
    /// Child categories.
    #[serde(default)]
    pub sub_categories: Vec<Category>,
}

/// Parsed Prowlarr health check.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheck {
    /// Check source token.
    #[serde(default)]
    pub source: String,
    /// Check type (`warning` or `error`).
    #[serde(rename = "type", default)]
    pub kind: String,
    /// Advisory message (never placed into errors or logs).
    #[serde(default)]
    pub message: String,
    /// Optional wiki URL.
    #[serde(default)]
    pub wiki_url: Option<String>,
}

/// Parsed Prowlarr indexer status entry.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IndexerStatus {
    /// Indexer id.
    pub indexer_id: i64,
    /// RFC 3339 UTC timestamp until which the indexer is blocked.
    #[serde(default)]
    pub disabled_till: Option<String>,
    /// Most recent failure timestamp.
    #[serde(default)]
    pub most_recent_failure: Option<String>,
    /// Initial failure timestamp.
    #[serde(default)]
    pub initial_failure: Option<String>,
}

/// Search parameters sent to Prowlarr `/api/v1/search`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProwlarrSearchQuery {
    /// Free-text query (may be empty for browse when called directly).
    pub query: String,
    /// Indexer ids; defaults to `[-2]` (all torrent indexers).
    pub indexer_ids: Vec<i64>,
    /// Torznab/Newznab category ids.
    pub categories: Vec<i32>,
    /// Requested page size (1..=100).
    pub limit: u32,
    /// Result offset.
    pub offset: u32,
}

impl ProwlarrSearchQuery {
    /// Creates a torrent-only search query with Prowlarr's all-torrent selector.
    #[must_use]
    pub fn new(query: impl Into<String>, limit: u32) -> Self {
        Self {
            query: query.into(),
            indexer_ids: vec![-2],
            categories: Vec::new(),
            limit: limit.clamp(1, 100),
            offset: 0,
        }
    }
}

/// Optional Prowlarr provider.
pub struct ProwlarrProvider {
    base: Url,
    key: ApiKey,
    client: reqwest::Client,
    policy: UrlPolicy,
    allow_private_for_tests: bool,
    retry_base: Duration,
}

impl fmt::Debug for ProwlarrProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProwlarrProvider")
            .field("base_origin", &self.base.origin().ascii_serialization())
            .field("key", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl ProwlarrProvider {
    /// Creates a Prowlarr provider from a validated base URL and API key.
    pub fn new(
        base_url: &str,
        key: ApiKey,
        network: &SearchNetwork,
    ) -> Result<Self, SearchConfigError> {
        let base = validate_provider_url("prowlarr_url", base_url)?;
        Self::build(base, key, network, false, DEFAULT_RETRY_BASE).map_err(|_| SearchConfigError {
            field: "prowlarr_url",
            rule: "network_policy",
        })
    }

    /// Creates a loopback-test provider with short retry delays. Available
    /// only with the non-default `testing` feature or in unit tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn for_test_base(
        base_url: &str,
        key: ApiKey,
        network: &SearchNetwork,
    ) -> Result<Self, SearchConfigError> {
        let base = validate_provider_url("prowlarr_url", base_url)?;
        Self::build(base, key, network, true, Duration::from_millis(1)).map_err(|_| {
            SearchConfigError {
                field: "prowlarr_url",
                rule: "network_policy",
            }
        })
    }

    fn build(
        base: Url,
        key: ApiKey,
        network: &SearchNetwork,
        allow_private_for_tests: bool,
        retry_base: Duration,
    ) -> Result<Self, ProviderError> {
        let policy = UrlPolicy::configured(&base);
        let client = build_client(network, &policy, allow_private_for_tests)?;
        Ok(Self {
            base,
            key,
            client,
            policy,
            allow_private_for_tests,
            retry_base,
        })
    }

    fn endpoint(&self, relative: &str) -> Result<Url, ProviderError> {
        let mut url = self.base.clone();
        let mut path = url.path().trim_end_matches('/').to_owned();
        path.push('/');
        path.push_str(relative);
        url.set_path(&path);
        url.set_query(None);
        url.set_fragment(None);
        ensure_url_allowed(&self.policy, &url, self.allow_private_for_tests)?;
        Ok(url)
    }

    fn auth_headers(&self) -> Result<HeaderMap, ProviderError> {
        let mut headers = HeaderMap::new();
        let value = HeaderValue::from_str(self.key.expose())
            .map_err(|_| ProviderError::new(ProviderErrorKind::Failed, "invalid_configuration"))?;
        headers.insert(PROWLARR_API_KEY_HEADER, value);
        Ok(headers)
    }

    fn log_retry(operation: &'static str, attempt: u32) {
        tracing::debug!(
            provider = "prowlarr",
            operation,
            attempt,
            "retrying Prowlarr request"
        );
    }

    async fn sleep_retry(
        &self,
        attempt: u32,
        cancel: &CancellationToken,
    ) -> Result<(), ProviderError> {
        let factor = 1_u32.checked_shl(attempt.min(8)).unwrap_or(256);
        let base_ms = u64::try_from(self.retry_base.as_millis()).unwrap_or(0);
        let jitter_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| u64::from(elapsed.subsec_nanos() % 100))
            .min(base_ms.max(1));
        let delay = self
            .retry_base
            .saturating_mul(factor)
            .saturating_add(Duration::from_millis(jitter_ms));
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(ProviderError::new(ProviderErrorKind::Unavailable, "cancelled")),
            () = tokio::time::sleep(delay) => Ok(()),
        }
    }

    /// Sends an authenticated GET with ADR-0005 retries and status mapping.
    async fn get(
        &self,
        operation: &'static str,
        url: Url,
        timeout: Duration,
        cap: usize,
        cancel: &CancellationToken,
    ) -> Result<RawResponse, ProviderError> {
        let mut retries_left = MAX_RETRIES;
        let mut attempt = 0_u32;
        loop {
            let request = self.client.get(url.clone()).headers(self.auth_headers()?);
            let outcome = execute(request, cap, timeout, cancel).await;
            let retryable = match &outcome {
                Ok(response) => {
                    if response.status == 429 {
                        let reason = if response
                            .media_type()
                            .as_deref()
                            .is_some_and(|media| media.contains("xml"))
                        {
                            "indexer_backoff"
                        } else {
                            "rate_limited"
                        };
                        return Err(ProviderError::rate_limited(
                            reason,
                            response.retry_after_secs,
                        ));
                    }
                    (500..=599).contains(&response.status)
                }
                Err(TransportFailure::Timeout | TransportFailure::Unreachable) => true,
                Err(failure) => return Err(map_transport_failure(*failure, false)),
            };
            if retryable && retries_left > 0 {
                retries_left -= 1;
                attempt = attempt.saturating_add(1);
                Self::log_retry(operation, attempt);
                self.sleep_retry(attempt, cancel).await?;
                continue;
            }
            let response = match outcome {
                Ok(response) => response,
                Err(failure) => return Err(map_transport_failure(failure, false)),
            };
            if response.is_success() {
                return Ok(response);
            }
            return Err(classify_non_retryable_status(operation, &response, false));
        }
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        operation: &'static str,
        url: Url,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<T, ProviderError> {
        let response = self
            .get(operation, url, timeout, MAX_PROVIDER_RESPONSE_BYTES, cancel)
            .await?;
        if !response.has_json_content_type() {
            return Err(ProviderError::new(
                ProviderErrorKind::Failed,
                "invalid_content_type",
            ));
        }
        serde_json::from_slice::<T>(&response.body)
            .map_err(|_| ProviderError::new(ProviderErrorKind::Failed, "invalid_response"))
    }

    /// Fetches and parses `/api/v1/system/status`.
    pub async fn system_status(
        &self,
        cancel: &CancellationToken,
    ) -> Result<SystemStatus, ProviderError> {
        let url = self.endpoint("api/v1/system/status")?;
        let status: SystemStatus = self
            .get_json("system_status", url, API_TIMEOUT, cancel)
            .await?;
        if status.app_name.trim().is_empty() || status.version.trim().is_empty() {
            return Err(ProviderError::new(
                ProviderErrorKind::Failed,
                "invalid_response",
            ));
        }
        Ok(status)
    }

    /// Fetches and parses `/api/v1/indexer`.
    pub async fn indexers(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Vec<Indexer>, ProviderError> {
        let url = self.endpoint("api/v1/indexer")?;
        self.get_json("indexers", url, API_TIMEOUT, cancel).await
    }

    async fn health_list(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Vec<HealthCheck>, ProviderError> {
        let url = self.endpoint("api/v1/health")?;
        self.get_json("health", url, API_TIMEOUT, cancel).await
    }

    /// Fetches `/api/v1/health`, mapping the all-indexers-unavailable error to
    /// a typed provider error.
    pub async fn health(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Vec<HealthCheck>, ProviderError> {
        let checks = self.health_list(cancel).await?;
        if checks.iter().any(health_check_is_all_unavailable) {
            return Err(ProviderError::new(
                ProviderErrorKind::Unavailable,
                "all_indexers_unavailable",
            ));
        }
        Ok(checks)
    }

    /// Fetches and parses `/api/v1/indexerstatus`.
    pub async fn indexer_status(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Vec<IndexerStatus>, ProviderError> {
        let url = self.endpoint("api/v1/indexerstatus")?;
        self.get_json("indexer_status", url, API_TIMEOUT, cancel)
            .await
    }

    /// Runs a connection test against `/api/v1/system/status`.
    pub async fn test_connection(
        &self,
        cancel: &CancellationToken,
    ) -> Result<ConnectionInfo, ProviderError> {
        let status = self.system_status(cancel).await?;
        Ok(ConnectionInfo {
            app_name: sanitize_text(&status.app_name, crate::MAX_SOURCE_LABEL_CHARS),
            version: sanitize_text(&status.version, 64),
            instance_name: status
                .instance_name
                .as_deref()
                .and_then(|name| sanitize_text(name, crate::MAX_SOURCE_LABEL_CHARS)),
        })
    }

    /// Runs a search with explicit indexer/category/offset parameters.
    pub async fn search_query(
        &self,
        query: &ProwlarrSearchQuery,
        cancel: &CancellationToken,
    ) -> Result<ProviderSearchResult, ProviderError> {
        if query.query.chars().any(char::is_control) || query.query.trim().chars().count() > 128 {
            return Err(ProviderError::new(
                ProviderErrorKind::InvalidQuery,
                "invalid_query",
            ));
        }
        let trimmed = query.query.trim();
        let limit = query.limit.clamp(1, 100);
        let indexer_ids = if query.indexer_ids.is_empty() {
            vec![-2]
        } else {
            query.indexer_ids.clone()
        };
        let mut url = self.endpoint("api/v1/search")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("query", trimmed);
            pairs.append_pair("type", "search");
            for id in &indexer_ids {
                pairs.append_pair("indexerIds", &id.to_string());
            }
            for category in &query.categories {
                pairs.append_pair("categories", &category.to_string());
            }
            pairs.append_pair("limit", &limit.to_string());
            pairs.append_pair("offset", &query.offset.to_string());
        }
        let releases = self.fetch_search_releases(url, cancel).await?;
        let statuses = self.indexer_status(cancel).await.unwrap_or_default();
        let blocked = blocked_statuses(&statuses);
        let mut degraded: Vec<DegradedIndexer> = Vec::new();
        if !blocked.is_empty() {
            let indexers = self.indexers(cancel).await.unwrap_or_default();
            let names: BTreeMap<i64, String> = indexers
                .iter()
                .filter_map(|indexer| {
                    sanitize_text(&indexer.name, crate::MAX_SOURCE_LABEL_CHARS)
                        .map(|name| (indexer.id, name))
                })
                .collect();
            for entry in &blocked {
                degraded.push(DegradedIndexer {
                    indexer_id: entry.indexer_id,
                    name: names.get(&entry.indexer_id).cloned(),
                    retry_after_secs: entry.retry_after_secs,
                });
            }
            if releases.is_empty() && all_torrent_indexers_blocked(&indexers, &blocked) {
                return Err(ProviderError::new(
                    ProviderErrorKind::Unavailable,
                    "all_indexers_unavailable",
                ));
            }
        }
        if releases.is_empty() {
            if let Ok(checks) = self.health_list(cancel).await
                && checks.iter().any(health_check_is_all_unavailable)
            {
                return Err(ProviderError::new(
                    ProviderErrorKind::Unavailable,
                    "all_indexers_unavailable",
                ));
            }
            log_outcome(ProviderId::Prowlarr, "search", "empty");
            return Ok(ProviderSearchResult {
                releases: Vec::new(),
                degraded: Vec::new(),
            });
        }
        log_outcome(
            ProviderId::Prowlarr,
            "search",
            if degraded.is_empty() { "ok" } else { "partial" },
        );
        Ok(ProviderSearchResult { releases, degraded })
    }

    async fn fetch_search_releases(
        &self,
        url: Url,
        cancel: &CancellationToken,
    ) -> Result<Vec<SearchRelease>, ProviderError> {
        let response = self
            .get(
                "search",
                url,
                SEARCH_TIMEOUT,
                MAX_PROVIDER_RESPONSE_BYTES,
                cancel,
            )
            .await?;
        parse_search_body(&self.base, &response.body)
    }
}

/// Parses and validates a Prowlarr `/api/v1/search` JSON response body.
pub(crate) fn parse_search_body(
    base: &Url,
    body: &[u8],
) -> Result<Vec<SearchRelease>, ProviderError> {
    let raw: Vec<Value> = serde_json::from_slice(body)
        .map_err(|_| ProviderError::new(ProviderErrorKind::Failed, "invalid_response"))?;
    let mut releases = Vec::new();
    for raw_item in &raw {
        let Some(object) = raw_item.as_object() else {
            continue;
        };
        let index = releases.len();
        if let Some(release) = validate_release(base, object, index) {
            releases.push(release);
        }
    }
    Ok(releases)
}

/// Validates one Prowlarr search result object against the configured origin.
pub(crate) fn validate_release(
    base: &Url,
    object: &Map<String, Value>,
    index: usize,
) -> Option<SearchRelease> {
    let title = sanitize_text(object.get("title")?.as_str()?, crate::MAX_TITLE_CHARS)?;
    let protocol = object.get("protocol")?.as_str()?;
    if !protocol.eq_ignore_ascii_case("torrent") {
        return None;
    }
    let info_hash = match optional_string(object, "infoHash") {
        Ok(value) => parse_optional_info_hash(value).ok()?,
        Err(()) => return None,
    };
    let size_bytes = match object.get("size") {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => {
            let value = number.as_i64()?;
            parse_optional_size_i64(Some(value)).ok()?
        }
        Some(_) => return None,
    };
    let seeders = optional_count(object, "seeders").ok()?;
    let leechers = optional_count(object, "leechers").ok()?;
    let source_label = match optional_string(object, "indexer") {
        Ok(value) => value.and_then(|label| sanitize_text(label, crate::MAX_SOURCE_LABEL_CHARS)),
        Err(()) => return None,
    };
    let published_unix_secs = match optional_string(object, "publishDate") {
        Ok(value) => value.and_then(parse_rfc3339_unix),
        Err(()) => return None,
    };
    let category_ids = parse_categories(object.get("categories"));

    let Ok(download_url) = optional_string(object, "downloadUrl") else {
        return None;
    };
    let Ok(magnet_url) = optional_string(object, "magnetUrl") else {
        return None;
    };
    let mut parsed_download = None;
    let mut parsed_magnet = None;
    if let Some(raw) = download_url {
        parsed_download = Some(parse_result_url(raw, base).ok()?);
    }
    if let Some(raw) = magnet_url {
        parsed_magnet = Some(parse_result_url(raw, base).ok()?);
    }
    let source = choose_source(parsed_download, parsed_magnet)?;
    let info_hash = match &source {
        ReleaseSource::Magnet(link) => {
            if info_hash.is_some_and(|hash| hash != link.info_hash()) {
                return None;
            }
            Some(link.info_hash())
        }
        _ => info_hash,
    };
    Some(SearchRelease {
        provider: ProviderId::Prowlarr,
        result_id: format!("prowlarr-{index}"),
        title,
        info_hash,
        size_bytes,
        seeders,
        leechers,
        category_ids,
        source_label,
        published_unix_secs,
        source,
    })
}

fn optional_string<'a>(object: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if value.is_empty() => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.as_str())),
        Some(_) => Err(()),
    }
}

fn optional_count(object: &Map<String, Value>, key: &str) -> Result<Option<u32>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => Ok(number.as_i64().and_then(clamp_count)),
        Some(_) => Err(()),
    }
}

fn parse_categories(value: Option<&Value>) -> Vec<i32> {
    let mut categories = Vec::new();
    let Some(Value::Array(entries)) = value else {
        return categories;
    };
    for entry in entries {
        let Some(id) = entry.get("id").and_then(Value::as_i64) else {
            continue;
        };
        let Ok(id) = i32::try_from(id) else {
            continue;
        };
        if id > 0
            && !categories.contains(&id)
            && categories.len() < crate::model::MAX_RELEASE_CATEGORIES
        {
            categories.push(id);
        }
    }
    categories
}

fn choose_source(
    download: Option<ParsedResultUrl>,
    magnet: Option<ParsedResultUrl>,
) -> Option<ReleaseSource> {
    match (download, magnet) {
        (Some(ParsedResultUrl::Magnet(link)), _) | (_, Some(ParsedResultUrl::Magnet(link))) => {
            Some(ReleaseSource::Magnet(link))
        }
        (Some(ParsedResultUrl::Proxy(url)), _) | (None, Some(ParsedResultUrl::Proxy(url))) => {
            Some(ReleaseSource::ProwlarrProxy(url))
        }
        (None, None) => None,
    }
}

enum ParsedResultUrl {
    Magnet(MagnetLink),
    Proxy(Url),
}

fn parse_result_url(raw: &str, base: &Url) -> Result<ParsedResultUrl, ()> {
    if raw.is_empty()
        || raw.len() > MAX_RESULT_URL_BYTES
        || raw.chars().any(char::is_control)
        || raw.trim() != raw
    {
        return Err(());
    }
    let is_magnet = raw
        .as_bytes()
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"magnet:"));
    if is_magnet {
        return MagnetLink::parse(raw)
            .map(ParsedResultUrl::Magnet)
            .map_err(|_| ());
    }
    let mut url = Url::parse(raw).map_err(|_| ())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(());
    }
    if !same_origin(&url, base) {
        return Err(());
    }
    strip_query_parameters(&mut url, &["apikey"]);
    url.set_fragment(None);
    Ok(ParsedResultUrl::Proxy(url))
}

fn strip_query_parameters(url: &mut Url, names: &[&str]) {
    let filtered: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| !names.iter().any(|name| key.eq_ignore_ascii_case(name)))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    url.set_query(None);
    if !filtered.is_empty() {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in filtered {
            serializer.append_pair(&key, &value);
        }
        let query = serializer.finish();
        url.set_query(Some(&query));
    }
}

fn map_transport_failure(failure: TransportFailure, download: bool) -> ProviderError {
    let kind = if download {
        ProviderErrorKind::DownloadFailed
    } else {
        ProviderErrorKind::Failed
    };
    match failure {
        TransportFailure::Cancelled => ProviderError::new(
            if download {
                ProviderErrorKind::DownloadFailed
            } else {
                ProviderErrorKind::Unavailable
            },
            "cancelled",
        ),
        TransportFailure::Timeout => ProviderError::new(
            if download {
                ProviderErrorKind::DownloadFailed
            } else {
                ProviderErrorKind::Unavailable
            },
            "timeout",
        ),
        TransportFailure::Unreachable => ProviderError::new(
            if download {
                ProviderErrorKind::DownloadFailed
            } else {
                ProviderErrorKind::Unavailable
            },
            "unreachable",
        ),
        TransportFailure::RedirectRejected => ProviderError::new(kind, "redirect_rejected"),
        TransportFailure::TooLarge => ProviderError::new(kind, "response_too_large"),
    }
}

fn classify_non_retryable_status(
    operation: &'static str,
    response: &RawResponse,
    download: bool,
) -> ProviderError {
    let failed_kind = if download {
        ProviderErrorKind::DownloadFailed
    } else {
        ProviderErrorKind::Failed
    };
    match response.status {
        401 | 403 => ProviderError::new(failed_kind, "unauthorized"),
        404 => ProviderError::new(
            if download {
                ProviderErrorKind::DownloadFailed
            } else {
                ProviderErrorKind::Failed
            },
            "not_found",
        ),
        400 => {
            if download {
                ProviderError::new(ProviderErrorKind::DownloadFailed, "download_rejected")
            } else {
                classify_search_bad_request(response)
            }
        }
        408 => ProviderError::new(failed_kind, "timeout"),
        429 => ProviderError::rate_limited("rate_limited", response.retry_after_secs),
        500..=599 => ProviderError::new(
            if download {
                failed_kind
            } else {
                ProviderErrorKind::Unavailable
            },
            if download {
                "download_rejected"
            } else {
                "server_error"
            },
        ),
        _ => {
            let _ = operation;
            ProviderError::new(
                failed_kind,
                if download {
                    "download_rejected"
                } else {
                    "unexpected_status"
                },
            )
        }
    }
}

fn classify_search_bad_request(response: &RawResponse) -> ProviderError {
    if let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(&response.body) {
        if let Some(message) = object.get("message").and_then(Value::as_str) {
            if message == ALL_INDEXERS_UNAVAILABLE_MESSAGE
                || message == ALL_INDEXERS_UNAVAILABLE_MESSAGE_ACTUAL
            {
                return ProviderError::new(
                    ProviderErrorKind::Unavailable,
                    "all_indexers_unavailable",
                );
            }
            if object.contains_key("errors") {
                return ProviderError::new(ProviderErrorKind::Failed, "invalid_request");
            }
        }
        if object.contains_key("errors") {
            return ProviderError::new(ProviderErrorKind::Failed, "invalid_request");
        }
    }
    ProviderError::new(ProviderErrorKind::Failed, "invalid_request")
}

fn health_check_is_all_unavailable(check: &HealthCheck) -> bool {
    check.kind.eq_ignore_ascii_case("error")
        && check.message.trim() == HEALTH_ALL_UNAVAILABLE_MESSAGE
}

struct BlockedEntry {
    indexer_id: i64,
    retry_after_secs: Option<u64>,
}

fn blocked_statuses(statuses: &[IndexerStatus]) -> Vec<BlockedEntry> {
    let now = jiff::Timestamp::now();
    let mut blocked = Vec::new();
    for status in statuses {
        let Some(until) = status
            .disabled_till
            .as_deref()
            .and_then(|raw| raw.parse::<jiff::Timestamp>().ok())
        else {
            continue;
        };
        if until > now {
            let remaining = until.as_second().saturating_sub(now.as_second()).max(0);
            let retry_after_secs = u64::try_from(remaining).ok();
            blocked.push(BlockedEntry {
                indexer_id: status.indexer_id,
                retry_after_secs,
            });
        }
    }
    blocked
}

fn all_torrent_indexers_blocked(indexers: &[Indexer], blocked: &[BlockedEntry]) -> bool {
    let blocked_ids: BTreeSet<i64> = blocked.iter().map(|entry| entry.indexer_id).collect();
    let torrent_ids: Vec<i64> = indexers
        .iter()
        .filter(|indexer| indexer.enable && indexer.protocol.eq_ignore_ascii_case("torrent"))
        .map(|indexer| indexer.id)
        .collect();
    !torrent_ids.is_empty() && torrent_ids.iter().all(|id| blocked_ids.contains(id))
}

#[async_trait]
impl SearchProvider for ProwlarrProvider {
    fn id(&self) -> ProviderId {
        ProviderId::Prowlarr
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::of(ProviderId::Prowlarr)
    }

    async fn search(
        &self,
        request: ProviderSearchRequest,
        cancel: &CancellationToken,
    ) -> Result<ProviderSearchResult, ProviderError> {
        let query = validate_query(&request.query)?;
        let search = ProwlarrSearchQuery::new(query, request.limit);
        self.search_query(&search, cancel).await
    }

    async fn download(
        &self,
        release: &SearchRelease,
        cancel: &CancellationToken,
    ) -> Result<SearchDownload, ProviderError> {
        match &release.source {
            ReleaseSource::Magnet(link) => Ok(SearchDownload::Magnet(link.clone())),
            ReleaseSource::ProwlarrProxy(url) => {
                self.download_proxy(url, release.info_hash, cancel).await
            }
            ReleaseSource::TorrentUrl(_) => Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "invalid_source",
            )),
        }
    }
}

impl ProwlarrProvider {
    async fn download_proxy(
        &self,
        url: &Url,
        expected_hash: Option<InfoHash>,
        cancel: &CancellationToken,
    ) -> Result<SearchDownload, ProviderError> {
        if !same_origin(url, &self.base) {
            return Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "unsafe_url",
            ));
        }
        ensure_url_allowed(&self.policy, url, self.allow_private_for_tests)
            .map_err(|_| ProviderError::new(ProviderErrorKind::DownloadFailed, "unsafe_url"))?;
        let mut headers = self.auth_headers().map_err(|_| {
            ProviderError::new(ProviderErrorKind::DownloadFailed, "invalid_configuration")
        })?;
        headers.insert(
            reqwest::header::ACCEPT,
            HeaderValue::from_static("application/x-bittorrent"),
        );
        let request = self.client.get(url.clone()).headers(headers);
        let response = execute(
            request,
            MAX_TORRENT_BYTES.saturating_add(1),
            DOWNLOAD_TIMEOUT,
            cancel,
        )
        .await
        .map_err(|failure| map_transport_failure(failure, true))?;
        if response.status == 429 {
            return Err(ProviderError::rate_limited(
                "indexer_backoff",
                response.retry_after_secs,
            ));
        }
        if !response.is_success() {
            return Err(classify_non_retryable_status("download", &response, true));
        }
        if response.body.len() > MAX_TORRENT_BYTES {
            return Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "response_too_large",
            ));
        }
        if response.media_type().as_deref() != Some("application/x-bittorrent") {
            return Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "invalid_content_type",
            ));
        }
        let validated =
            validate_torrent(response.body, expected_hash).map_err(|error| match error {
                TorrentValidationError::InfoHashMismatch => {
                    ProviderError::new(ProviderErrorKind::DownloadFailed, "info_hash_mismatch")
                }
                TorrentValidationError::Malformed
                | TorrentValidationError::MissingInfo
                | TorrentValidationError::InvalidInfo => {
                    ProviderError::new(ProviderErrorKind::DownloadFailed, "invalid_torrent")
                }
            })?;
        log_outcome(ProviderId::Prowlarr, "download", "ok");
        Ok(SearchDownload::Torrent(validated))
    }
}

/// Parses a provider URL setting into a validated Prowlarr base URL.
pub fn validate_prowlarr_url(raw: &str) -> Result<Url, SearchConfigError> {
    validate_provider_url("prowlarr_url", raw)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::test_support::{StubRequest, StubResponse, StubServer, fixture, test_client};

    const TEST_KEY: &str = "prowlarr-test-key-sentinel-9812";

    fn key() -> ApiKey {
        ApiKey::new(TEST_KEY).expect("test key")
    }

    fn provider_for(server: &StubServer) -> ProwlarrProvider {
        let base = server.url();
        let policy = UrlPolicy::configured(&base);
        ProwlarrProvider {
            base,
            key: key(),
            client: test_client(&policy).expect("test client"),
            policy,
            allow_private_for_tests: true,
            retry_base: Duration::from_millis(1),
        }
    }

    fn provider_for_base(base: Url) -> ProwlarrProvider {
        let policy = UrlPolicy::configured(&base);
        ProwlarrProvider {
            base,
            key: key(),
            client: test_client(&policy).expect("test client"),
            policy,
            allow_private_for_tests: true,
            retry_base: Duration::from_millis(1),
        }
    }

    fn request(query: &str, limit: u32) -> ProviderSearchRequest {
        ProviderSearchRequest {
            query: query.to_owned(),
            limit,
        }
    }

    fn future_timestamp() -> String {
        let now = jiff::Timestamp::now();
        jiff::Timestamp::from_second(now.as_second().saturating_add(120))
            .expect("future timestamp")
            .to_string()
    }

    fn search_request_count(requests: &[StubRequest]) -> usize {
        requests
            .iter()
            .filter(|request| request.path == "/api/v1/search")
            .count()
    }

    #[tokio::test]
    async fn connection_test_uses_header_and_redacts_key() {
        let status_body = fixture("prowlarr/system-status.json");
        let server = StubServer::start(move |request| {
            if request.path == "/api/v1/system/status" {
                StubResponse::json(200, status_body.clone())
            } else {
                StubResponse::json(404, "{}")
            }
        })
        .await;
        let provider = provider_for(&server);
        let info = provider
            .test_connection(&CancellationToken::new())
            .await
            .expect("connection test");
        assert_eq!(info.app_name.as_deref(), Some("Prowlarr"));
        assert_eq!(info.version.as_deref(), Some("3.2.1.5871"));
        assert_eq!(info.instance_name.as_deref(), Some("Prowlarr"));

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let request = requests.first().expect("request");
        assert_eq!(request.path, "/api/v1/system/status");
        assert!(request.query.is_empty(), "API key must never be in the URL");
        assert_eq!(
            request.headers.get("x-api-key").map(String::as_str),
            Some(TEST_KEY)
        );
        let debug = format!("{provider:?}");
        assert!(!debug.contains(TEST_KEY));
        assert!(debug.contains("redacted"));
        server.stop().await;
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn search_fixture_returns_validated_releases_and_proxies_download() {
        let base = Arc::new(Mutex::new(String::new()));
        let holder = Arc::clone(&base);
        let search_body = fixture("prowlarr/search.json");
        let torrent_bytes: &'static [u8] =
            include_bytes!("../../../fixtures/prowlarr/download.torrent");
        let server = StubServer::start(move |request| {
            let base = holder.lock().expect("base").clone();
            match request.path.as_str() {
                "/api/v1/search" => {
                    StubResponse::json(200, search_body.replace("http://127.0.0.1:9696", &base))
                }
                "/api/v1/indexerstatus" | "/api/v1/health" => StubResponse::json(200, "[]"),
                "/api/v1/indexer" => StubResponse::json(200, fixture("prowlarr/indexers.json")),
                "/1/download" => StubResponse::text(200, "application/x-bittorrent", torrent_bytes),
                _ => StubResponse::json(404, "{}"),
            }
        })
        .await;
        *base.lock().expect("base") = server.base_url();
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let result = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect("search");
        assert_eq!(result.releases.len(), 4);
        assert_eq!(result.degraded.len(), 0);
        let first = result.releases.first().expect("first release");
        assert_eq!(first.provider, ProviderId::Prowlarr);
        assert_eq!(first.title, "Swarm Legal Test Clip 2026 1080p WEB-DL x264");
        assert_eq!(
            first.info_hash.expect("hash").to_hex(),
            "e518da0db3c42d45b23fcac724077c37b2b1278b"
        );
        assert_eq!(first.size_bytes, Some(734_003_200));
        assert_eq!(first.seeders, Some(42));
        assert_eq!(first.leechers, Some(5));
        assert_eq!(first.category_ids, vec![2040, 102_040]);
        assert_eq!(first.source_label.as_deref(), Some("Swarm Local Torznab"));
        assert_eq!(first.published_unix_secs, Some(1_798_286_400));
        assert!(first.fetches_torrent_bytes());
        let ReleaseSource::ProwlarrProxy(stored_url) = &first.source else {
            panic!("fixture Prowlarr result must be a proxy download URL");
        };
        assert!(
            stored_url
                .query_pairs()
                .all(|(name, _)| !name.eq_ignore_ascii_case("apikey"))
        );
        assert!(
            stored_url
                .query_pairs()
                .any(|(name, value)| name == "link" && value == "SCRUBBED_LINK")
        );
        assert!(same_origin(stored_url, &provider.base));
        assert_eq!(
            result.releases.get(3).expect("fourth release").title,
            "Swarm Legal Test Anime S02E03 1080p 日本語"
        );

        let download = provider.download(first, &cancel).await.expect("download");
        let SearchDownload::Torrent(validated) = download else {
            panic!("proxy download must return torrent bytes");
        };
        assert_eq!(
            validated.info_hash.to_hex(),
            "e518da0db3c42d45b23fcac724077c37b2b1278b"
        );
        assert_eq!(validated.bytes.as_ref(), torrent_bytes);

        let requests = server.requests();
        let search_requests: Vec<&StubRequest> = requests
            .iter()
            .filter(|request| request.path == "/api/v1/search")
            .collect();
        assert_eq!(search_requests.len(), 1);
        let search_request = search_requests.first().expect("search request");
        assert_eq!(
            search_request.headers.get("x-api-key").map(String::as_str),
            Some(TEST_KEY)
        );
        assert!(
            search_request
                .query
                .iter()
                .all(|(name, _)| !name.eq_ignore_ascii_case("apikey"))
        );
        assert!(
            search_request
                .query
                .contains(&("query".to_owned(), "legal".to_owned()))
        );
        assert!(
            search_request
                .query
                .contains(&("type".to_owned(), "search".to_owned()))
        );
        assert!(
            search_request
                .query
                .contains(&("indexerIds".to_owned(), "-2".to_owned()))
        );
        assert!(
            search_request
                .query
                .contains(&("limit".to_owned(), "50".to_owned()))
        );
        assert!(
            search_request
                .query
                .contains(&("offset".to_owned(), "0".to_owned()))
        );

        let download_request = requests
            .iter()
            .find(|request| request.path == "/1/download")
            .expect("download request");
        assert_eq!(
            download_request
                .headers
                .get("x-api-key")
                .map(String::as_str),
            Some(TEST_KEY)
        );
        assert!(
            download_request
                .query
                .iter()
                .all(|(name, _)| !name.eq_ignore_ascii_case("apikey"))
        );
        assert!(
            download_request
                .query
                .iter()
                .all(|(_, value)| !value.contains(TEST_KEY))
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn reports_partial_failures_and_all_indexers_unavailable() {
        let future = future_timestamp();
        let blocked_two = format!(
            r#"[{{"indexerId":2,"disabledTill":"{future}"}},{{"indexerId":3,"disabledTill":"{future}"}}]"#
        );
        let search_body = fixture("prowlarr/search-partial-failure.json");
        let handler_blocked = blocked_two.clone();
        let base = Arc::new(Mutex::new(String::new()));
        let holder = Arc::clone(&base);
        let server = StubServer::start(move |request| {
            let base = holder.lock().expect("base").clone();
            match request.path.as_str() {
                "/api/v1/search" => {
                    StubResponse::json(200, search_body.replace("http://127.0.0.1:9696", &base))
                }
                "/api/v1/indexerstatus" => StubResponse::json(200, handler_blocked.clone()),
                "/api/v1/indexer" => StubResponse::json(200, fixture("prowlarr/indexers.json")),
                _ => StubResponse::json(200, "[]"),
            }
        })
        .await;
        *base.lock().expect("base") = server.base_url();
        let provider = provider_for(&server);
        let cancel = CancellationToken::new();
        let result = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect("partial results");
        assert_eq!(result.releases.len(), 4);
        assert_eq!(result.degraded.len(), 2);
        let first_degraded = result.degraded.first().expect("first degraded");
        let second_degraded = result.degraded.get(1).expect("second degraded");
        assert_eq!(first_degraded.indexer_id, 2);
        assert_eq!(
            first_degraded.name.as_deref(),
            Some("Swarm Failing Torznab")
        );
        assert!(
            first_degraded
                .retry_after_secs
                .is_some_and(|seconds| (1..=120).contains(&seconds))
        );
        assert_eq!(second_degraded.indexer_id, 3);
        assert_eq!(second_degraded.name.as_deref(), Some("Swarm Slow Torznab"));
        server.stop().await;

        // Empty search while every torrent indexer is blocked -> unavailable.
        let blocked_all = format!(
            r#"[{{"indexerId":1,"disabledTill":"{future}"}},{{"indexerId":2,"disabledTill":"{future}"}},{{"indexerId":3,"disabledTill":"{future}"}}]"#
        );
        let handler_all = blocked_all.clone();
        let server = StubServer::start(move |request| {
            if request.path == "/api/v1/indexerstatus" {
                StubResponse::json(200, handler_all.clone())
            } else if request.path == "/api/v1/indexer" {
                StubResponse::json(200, fixture("prowlarr/indexers.json"))
            } else {
                StubResponse::json(200, "[]")
            }
        })
        .await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect_err("all blocked");
        assert_eq!(error.kind, ProviderErrorKind::Unavailable);
        assert_eq!(error.reason, "all_indexers_unavailable");
        server.stop().await;

        // Empty search + health error -> all indexers unavailable.
        let health_body = fixture("prowlarr/health-all-blocked.json");
        let server = StubServer::start(move |request| {
            if request.path == "/api/v1/health" {
                StubResponse::json(200, health_body.clone())
            } else {
                StubResponse::json(200, "[]")
            }
        })
        .await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect_err("health unavailable");
        assert_eq!(error.kind, ProviderErrorKind::Unavailable);
        assert_eq!(error.reason, "all_indexers_unavailable");
        let health = provider.health(&cancel).await.expect_err("health error");
        assert_eq!(health.reason, "all_indexers_unavailable");
        server.stop().await;
    }

    #[tokio::test]
    async fn maps_fixture_error_responses_without_leaking_bodies() {
        let cancel = CancellationToken::new();

        // 401 empty body.
        let server = StubServer::start(|_| {
            StubResponse::text(401, "text/plain", format!("denied key {TEST_KEY}"))
        })
        .await;
        let provider = provider_for(&server);
        let error = provider.test_connection(&cancel).await.expect_err("401");
        assert_eq!(error.kind, ProviderErrorKind::Failed);
        assert_eq!(error.reason, "unauthorized");
        assert!(!error.to_string().contains(TEST_KEY));
        server.stop().await;

        // 403.
        let server = StubServer::start(|_| StubResponse::json(403, "{}")).await;
        let provider = provider_for(&server);
        let error = provider.test_connection(&cancel).await.expect_err("403");
        assert_eq!(error.reason, "unauthorized");
        server.stop().await;

        // 400 RFC 7807 validation body.
        let validation = fixture("prowlarr/errors/search-validation-400.json");
        let server = StubServer::start(move |_| StubResponse::json(400, validation.clone())).await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect_err("400");
        assert_eq!(error.kind, ProviderErrorKind::Failed);
        assert_eq!(error.reason, "invalid_request");
        server.stop().await;

        // 400 all-indexers-unavailable message.
        let unavailable = fixture("prowlarr/errors/search-all-blocked-400.json");
        let server = StubServer::start(move |_| StubResponse::json(400, unavailable.clone())).await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect_err("400 unavailable");
        assert_eq!(error.kind, ProviderErrorKind::Unavailable);
        assert_eq!(error.reason, "all_indexers_unavailable");
        server.stop().await;

        // 429 XML indexer backoff honors Retry-After and does not retry.
        let backoff = fixture("prowlarr/errors/download-indexer-backoff-429.xml");
        let server = StubServer::start(move |_| {
            StubResponse::xml(429, backoff.clone()).header("Retry-After", "55")
        })
        .await;
        let provider = provider_for(&server);
        let error = provider
            .search(request("legal", 50), &cancel)
            .await
            .expect_err("429");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited);
        assert_eq!(error.reason, "indexer_backoff");
        assert_eq!(error.retry_after_secs, Some(55));
        assert_eq!(server.requests().len(), 1);
        server.stop().await;

        // Non-JSON 200 response.
        let server = StubServer::start(|_| StubResponse::json(200, "not json")).await;
        let provider = provider_for(&server);
        let error = provider
            .test_connection(&cancel)
            .await
            .expect_err("bad json");
        assert_eq!(error.reason, "invalid_response");
        server.stop().await;

        let server =
            StubServer::start(|_| StubResponse::text(200, "text/html", "<html>login</html>")).await;
        let provider = provider_for(&server);
        let error = provider.test_connection(&cancel).await.expect_err("html");
        assert_eq!(error.reason, "invalid_content_type");
        server.stop().await;
    }

    #[tokio::test]
    async fn retries_bounded_server_errors_observes_cancel_and_rejects_cross_origin_redirects() {
        let cancel = CancellationToken::new();

        // Two 500s then success: one search + two bounded retries.
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = Arc::clone(&counter);
        let server = StubServer::start(move |request| {
            if request.path == "/api/v1/search" && counter_clone.fetch_add(1, Ordering::SeqCst) < 2
            {
                StubResponse::json(500, r#"{"message":"boom"}"#)
            } else {
                StubResponse::json(200, "[]")
            }
        })
        .await;
        let provider = provider_for(&server);
        let result = provider
            .search(request("legal", 10), &cancel)
            .await
            .expect("retry succeeds");
        assert_eq!(result.releases.len(), 0);
        assert_eq!(search_request_count(&server.requests()), 3);
        assert_eq!(counter.load(Ordering::SeqCst), 3);
        server.stop().await;

        // Three 500s exhaust the two retries.
        let server = StubServer::start(|_| StubResponse::json(500, "{}")).await;
        let provider = provider_for(&server);
        let error = provider.test_connection(&cancel).await.expect_err("500");
        assert_eq!(error.kind, ProviderErrorKind::Unavailable);
        assert_eq!(error.reason, "server_error");
        assert_eq!(server.requests().len(), 3);
        server.stop().await;

        // Cancellation aborts an in-flight request.
        let server = StubServer::start(|_| {
            StubResponse::json(200, fixture("prowlarr/system-status.json"))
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
            .test_connection(&cancel)
            .await
            .expect_err("cancelled");
        assert_eq!(error.reason, "cancelled");
        server.stop().await;

        // Connection refused on a closed loopback port.
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        drop(listener);
        let provider = provider_for_base(Url::parse(&format!("http://{addr}")).expect("url"));
        let error = provider
            .test_connection(&CancellationToken::new())
            .await
            .expect_err("unreachable");
        assert_eq!(error.kind, ProviderErrorKind::Unavailable);
        assert_eq!(error.reason, "unreachable");

        // Cross-origin redirect must not be followed or carry credentials.
        let other = StubServer::start(|_| StubResponse::json(200, "[]")).await;
        let location = format!("{}/api/v1/system/status", other.base_url());
        let server =
            StubServer::start(move |_| StubResponse::json(302, "").header("Location", &location))
                .await;
        let provider = provider_for(&server);
        let error = provider
            .test_connection(&CancellationToken::new())
            .await
            .expect_err("redirect rejected");
        assert_eq!(error.reason, "redirect_rejected");
        assert!(other.requests().is_empty());
        other.stop().await;
        server.stop().await;
    }

    #[tokio::test]
    async fn rejects_hostile_results_and_keeps_valid_magnets() {
        let base = Arc::new(Mutex::new(String::new()));
        let holder = Arc::clone(&base);
        let server = StubServer::start(move |request| {
            let base = holder.lock().expect("base").clone();
            match request.path.as_str() {
                "/api/v1/search" => {
                    let body = serde_json::json!([
                        {"title": "Valid Magnet", "protocol": "torrent", "magnetUrl": "magnet:?xt=urn:btih:1111111111111111111111111111111111111111&dn=Valid+Magnet", "size": 10, "seeders": 3, "leechers": -2, "indexer": "Idx", "publishDate": "2026-12-26T12:00:00Z", "categories": [{"id": 2040}]},
                        {"title": "Off Origin", "protocol": "torrent", "downloadUrl": "http://127.0.0.1:9/download", "size": 10},
                        {"title": "Same Origin", "protocol": "torrent", "downloadUrl": format!("{base}/1/download?apikey=SECRET-LEAK&link=x&file=y"), "infoHash": "2222222222222222222222222222222222222222", "size": 10, "seeders": -5, "leechers": 4},
                        {"title": "Mismatch", "protocol": "torrent", "infoHash": "2222222222222222222222222222222222222222", "magnetUrl": "magnet:?xt=urn:btih:3333333333333333333333333333333333333333", "size": 10},
                        {"title": "Bad Hash", "protocol": "torrent", "infoHash": "not-a-hash", "downloadUrl": format!("{base}/1/download?link=x"), "size": 10},
                        {"title": "Negative Size", "protocol": "torrent", "infoHash": "4444444444444444444444444444444444444444", "downloadUrl": format!("{base}/1/download?link=x"), "size": -1},
                        {"title": "Huge Size", "protocol": "torrent", "infoHash": "4444444444444444444444444444444444444444", "downloadUrl": format!("{base}/1/download?link=x"), "size": 9_007_199_254_740_993_i64},
                        {"title": "Usenet", "protocol": "usenet", "downloadUrl": format!("{base}/1/download?link=x"), "size": 10},
                        {"title": "Userinfo", "protocol": "torrent", "downloadUrl": "http://user:pass@127.0.0.1:9/1/download", "size": 10},
                        {"title": "Script", "protocol": "torrent", "magnetUrl": "javascript:alert(1)", "size": 10},
                        {"title": "  Hostile\u{0007}\u{202e}Title\n ", "protocol": "torrent", "infoHash": "5555555555555555555555555555555555555555", "downloadUrl": format!("{base}/1/download?link=x"), "size": 12, "indexer": "  Bad\u{0007}Idx  "}
                    ])
                    .to_string();
                    StubResponse::json(200, body)
                }
                _ => StubResponse::json(200, "[]"),
            }
        })
        .await;
        *base.lock().expect("base") = server.base_url();
        let provider = provider_for(&server);
        let result = provider
            .search(request("legal", 100), &CancellationToken::new())
            .await
            .expect("search");
        let titles: Vec<&str> = result
            .releases
            .iter()
            .map(|release| release.title.as_str())
            .collect();
        assert_eq!(titles, ["Valid Magnet", "Same Origin", "HostileTitle"]);
        let magnet_release = result.releases.first().expect("magnet release");
        assert!(magnet_release.is_magnet());
        assert_eq!(
            magnet_release.info_hash.expect("hash").to_hex(),
            "1111111111111111111111111111111111111111"
        );
        assert_eq!(magnet_release.seeders, Some(3));
        assert_eq!(magnet_release.leechers, None);
        let same_origin = result.releases.get(1).expect("proxy release");
        assert_eq!(same_origin.seeders, None);
        assert_eq!(same_origin.leechers, Some(4));
        let ReleaseSource::ProwlarrProxy(stored) = &same_origin.source else {
            panic!("expected proxy source");
        };
        assert!(
            stored
                .query_pairs()
                .all(|(name, value)| !name.eq_ignore_ascii_case("apikey")
                    && !value.contains("SECRET-LEAK"))
        );
        assert!(!format!("{same_origin:?}").contains("SECRET-LEAK"));
        let hostile = result.releases.get(2).expect("hostile release");
        assert_eq!(hostile.title, "HostileTitle");
        assert_eq!(hostile.source_label.as_deref(), Some("BadIdx"));
        server.stop().await;
    }

    #[tokio::test]
    async fn download_validates_status_content_type_hash_and_backoff() {
        let cancel = CancellationToken::new();
        let expected = "e518da0db3c42d45b23fcac724077c37b2b1278b"
            .parse::<InfoHash>()
            .expect("hash");
        let torrent_bytes = include_bytes!("../../../fixtures/prowlarr/download.torrent").to_vec();

        let build_release = |provider: &ProwlarrProvider| SearchRelease {
            provider: ProviderId::Prowlarr,
            result_id: "prowlarr-0".to_owned(),
            title: "Test".to_owned(),
            info_hash: Some(expected),
            size_bytes: Some(10),
            seeders: None,
            leechers: None,
            category_ids: Vec::new(),
            source_label: None,
            published_unix_secs: None,
            source: ReleaseSource::ProwlarrProxy(
                Url::parse(&format!("{}/1/download?link=x", provider.base)).expect("proxy url"),
            ),
        };

        // HTML body rejected.
        let server = StubServer::start(|_| {
            StubResponse::text(200, "text/html", "<html>not a torrent</html>")
        })
        .await;
        let provider = provider_for(&server);
        let error = provider
            .download(&build_release(&provider), &cancel)
            .await
            .expect_err("html");
        assert_eq!(error.kind, ProviderErrorKind::DownloadFailed);
        assert_eq!(error.reason, "invalid_content_type");
        server.stop().await;

        // Garbage torrent bytes rejected.
        let server = StubServer::start(|_| {
            StubResponse::text(200, "application/x-bittorrent", "d4:infoi1ee")
        })
        .await;
        let provider = provider_for(&server);
        let error = provider
            .download(&build_release(&provider), &cancel)
            .await
            .expect_err("invalid torrent");
        assert_eq!(error.reason, "invalid_torrent");
        server.stop().await;

        // Advertised hash mismatch rejected.
        let server = StubServer::start(move |_| {
            StubResponse::text(200, "application/x-bittorrent", torrent_bytes.clone())
        })
        .await;
        let provider = provider_for(&server);
        let mut mismatched = build_release(&provider);
        mismatched.info_hash = Some(
            "0123456789abcdef0123456789abcdef01234567"
                .parse::<InfoHash>()
                .expect("other hash"),
        );
        let error = provider
            .download(&mismatched, &cancel)
            .await
            .expect_err("mismatch");
        assert_eq!(error.reason, "info_hash_mismatch");
        server.stop().await;

        // 429 XML maps to indexer backoff with retry delay.
        let backoff = fixture("prowlarr/errors/download-indexer-backoff-429.xml");
        let server = StubServer::start(move |_| {
            StubResponse::xml(429, backoff.clone()).header("Retry-After", "55")
        })
        .await;
        let provider = provider_for(&server);
        let error = provider
            .download(&build_release(&provider), &cancel)
            .await
            .expect_err("429");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited);
        assert_eq!(error.reason, "indexer_backoff");
        assert_eq!(error.retry_after_secs, Some(55));
        server.stop().await;

        // 404 JSON and 500 JSON become typed download failures without body text.
        for (status, body_fixture, expected_reason) in [
            (
                404,
                fixture("prowlarr/errors/download-unknown-indexer-404.json"),
                "not_found",
            ),
            (
                500,
                fixture("prowlarr/errors/download-invalid-link-500.json"),
                "download_rejected",
            ),
        ] {
            let body = body_fixture.clone();
            let server = StubServer::start(move |_| StubResponse::json(status, body.clone())).await;
            let provider = provider_for(&server);
            let error = provider
                .download(&build_release(&provider), &cancel)
                .await
                .expect_err("download error");
            assert_eq!(error.kind, ProviderErrorKind::DownloadFailed);
            assert_eq!(error.reason, expected_reason);
            assert_eq!(server.requests().len(), 1);
            assert!(!error.to_string().contains("NzbDrone"));
            assert!(!error.to_string().contains(TEST_KEY));
            server.stop().await;
        }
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

        let base = Url::parse("https://prowlarr.invalid/").expect("base");
        let error = parse_search_body(&base, b"not-json").expect_err("malformed json");
        assert_eq!(error.reason, "invalid_response");

        let long_url = format!(
            "https://prowlarr.invalid/download/1?link={}",
            "a".repeat(MAX_RESULT_URL_BYTES)
        );
        let oversized_url = serde_json::json!([{
            "title": "Valid Title",
            "protocol": "torrent",
            "downloadUrl": long_url,
        }]);
        let releases = parse_search_body(&base, oversized_url.to_string().as_bytes())
            .expect("parse oversized url");
        assert_eq!(releases.len(), 0);

        let long_title = "T".repeat(crate::MAX_TITLE_CHARS.saturating_add(200));
        let oversized_title = serde_json::json!([{
            "title": long_title,
            "protocol": "torrent",
            "downloadUrl": "https://prowlarr.invalid/download/1",
        }]);
        let releases = parse_search_body(&base, oversized_title.to_string().as_bytes())
            .expect("parse oversized title");
        assert_eq!(releases.len(), 1);
        assert_eq!(
            releases.first().expect("release").title.chars().count(),
            crate::MAX_TITLE_CHARS
        );
    }
}
