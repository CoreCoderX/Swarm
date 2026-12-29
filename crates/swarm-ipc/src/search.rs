//! Search provider DTOs, conversions, and error mapping.
//!
//! Search results are untrusted provider metadata normalized by
//! `swarm-search`. DTOs render titles as plain strings, provider tokens as
//! stable snake_case identifiers, and never carry bytes, URLs, magnets, or
//! API keys. Download commands only pass the provider token and opaque result
//! id back to the core, which resolves the stored validated release.
//!
//! API key commands are write-only: setters accept a key string and never
//! return it, and provider status exposes only a `key_configured` boolean.

use serde::{Deserialize, Serialize};
use specta::Type;
use swarm_core::{
    CoreError, SearchDegradedIndexer, SearchProviderInfo, SearchProviderStatus, SearchResponse,
    SearchResult, SearchSettings,
};
use swarm_domain::{AppError, InfoHash};
use swarm_search::{ApiKeyPolicy, ConnectionInfo, ProviderCapabilities, ProviderId};

pub use swarm_search::{
    CODE_SEARCH_DOWNLOAD_FAILED, CODE_SEARCH_INVALID_QUERY, CODE_SEARCH_PROVIDER_FAILED,
    CODE_SEARCH_RATE_LIMITED, CODE_SEARCH_UNAVAILABLE,
};

/// Stable IPC code for a cancelled search.
pub const CODE_SEARCH_CANCELLED: &str = "search_cancelled";

/// Stable IPC code for an unavailable or failed secret store.
pub const CODE_SECRET_UNAVAILABLE: &str = "secret_unavailable";

/// Message key for [`CODE_SEARCH_INVALID_QUERY`].
pub const MESSAGE_SEARCH_INVALID_QUERY: &str = "error.search.invalid_query";

/// Message key for [`CODE_SEARCH_CANCELLED`].
pub const MESSAGE_SEARCH_CANCELLED: &str = "error.search.cancelled";

/// Message key for [`CODE_SEARCH_UNAVAILABLE`].
pub const MESSAGE_SEARCH_UNAVAILABLE: &str = "error.search.unavailable";

/// Message key for [`CODE_SEARCH_RATE_LIMITED`].
pub const MESSAGE_SEARCH_RATE_LIMITED: &str = "error.search.rate_limited";

/// Message key for [`CODE_SEARCH_PROVIDER_FAILED`].
pub const MESSAGE_SEARCH_PROVIDER_FAILED: &str = "error.search.provider_failed";

/// Message key for [`CODE_SEARCH_DOWNLOAD_FAILED`].
pub const MESSAGE_SEARCH_DOWNLOAD_FAILED: &str = "error.search.download_failed";

/// Message key for [`CODE_SECRET_UNAVAILABLE`] when a key is not configured.
pub const MESSAGE_SEARCH_KEY_MISSING: &str = "error.search.key_missing";

/// Message key for [`CODE_SECRET_UNAVAILABLE`] for other secret failures.
pub const MESSAGE_SECRET_UNAVAILABLE: &str = "error.search.secret_unavailable";

/// Search request DTO from the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequestDto {
    /// Raw query text; validated and trimmed by the core.
    pub query: String,
    /// Provider filter tokens; empty searches every enabled provider.
    pub providers: Vec<String>,
}

/// One degraded indexer reported during a partial provider result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DegradedIndexerDto {
    /// Provider-side indexer identifier.
    #[specta(type = specta_typescript::Number)]
    pub indexer_id: i64,
    /// Sanitized indexer name when available.
    pub name: Option<String>,
    /// Remaining backoff in seconds when known.
    #[specta(type = Option<specta_typescript::Number>)]
    pub retry_after_secs: Option<u64>,
}

/// Outcome of one provider within a search response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchProviderStatusDto {
    /// Provider token (`internet_archive`, `torrents_csv`, `prowlarr`, `torznab`).
    pub provider: String,
    /// `ok`, `partial`, `failed`, `disabled`, or `not_configured`.
    pub state: String,
    /// Stable search error code when `state` is `failed`.
    pub code: Option<String>,
    /// Stable reason token when available.
    pub reason: Option<String>,
    /// Server-requested retry delay in seconds when known.
    #[specta(type = Option<specta_typescript::Number>)]
    pub retry_after_secs: Option<u64>,
    /// Degraded indexers when `state` is `partial`.
    pub degraded: Vec<DegradedIndexerDto>,
    /// Raw release count from this provider before deduplication.
    pub result_count: u32,
}

/// One deduplicated search result rendered by the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchResultDto {
    /// Representative provider token.
    pub provider: String,
    /// Opaque provider-scoped result identifier used by `search_download`.
    pub result_id: String,
    /// Sanitized title text (never markup).
    pub title: String,
    /// Validated lowercase v1 info hash when the provider supplied one.
    pub info_hash: Option<String>,
    /// Validated release size in bytes when available.
    #[specta(type = Option<specta_typescript::Number>)]
    pub size_bytes: Option<u64>,
    /// Optional seeder count.
    pub seeders: Option<u32>,
    /// Optional leecher count.
    pub leechers: Option<u32>,
    /// Validated category identifiers.
    pub category_ids: Vec<i32>,
    /// Merged source/indexer labels, representative first.
    pub source_labels: Vec<String>,
    /// All providers that returned this infohash, in discovery order.
    pub providers: Vec<String>,
    /// Publication time as Unix seconds when available.
    #[specta(type = Option<specta_typescript::Number>)]
    pub published_unix_secs: Option<i64>,
    /// Whether the download resolves to a magnet without fetching bytes.
    pub is_magnet: bool,
}

/// Aggregated search response with per-provider outcomes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponseDto {
    /// Validated, trimmed query text.
    pub query: String,
    /// Deduplicated releases capped by the core.
    pub releases: Vec<SearchResultDto>,
    /// Per-provider outcomes in stable provider order.
    pub providers: Vec<SearchProviderStatusDto>,
    /// Whether any provider failed or returned a partial result.
    pub partial: bool,
}

/// Static provider capabilities exposed to the settings screen.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchProviderCapabilitiesDto {
    /// Whether the provider is enabled by default.
    pub default_enabled: bool,
    /// Whether the provider needs a user-configured base URL.
    pub configurable_url: bool,
    /// Whether the provider supports a connection test action.
    pub supports_connection_test: bool,
    /// `none`, `optional`, or `required`.
    pub api_key: String,
    /// Whether downloads fetch `.torrent` bytes (otherwise a magnet is built).
    pub fetches_torrent_bytes: bool,
}

/// Provider configuration and readiness reported to settings and search UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchProviderInfoDto {
    /// Provider token.
    pub provider: String,
    /// Whether the provider is enabled in persisted settings.
    pub enabled: bool,
    /// Whether the provider has everything needed to run a search right now.
    pub ready: bool,
    /// Stable configuration reason when enabled but not ready.
    pub reason: Option<String>,
    /// Whether an API key is stored; the key itself is never returned.
    pub key_configured: bool,
    /// Static provider capabilities.
    pub capabilities: SearchProviderCapabilitiesDto,
}

/// Result of a provider connection test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInfoDto {
    /// Reported application name, sanitized.
    pub app_name: Option<String>,
    /// Reported version, sanitized.
    pub version: Option<String>,
    /// Reported instance name, sanitized.
    pub instance_name: Option<String>,
}

/// Persisted search provider settings DTO; never contains API keys.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchSettingsDto {
    /// Whether the built-in Torrents-CSV provider is enabled.
    pub torrents_csv_enabled: bool,
    /// Whether the built-in Internet Archive provider is enabled.
    pub internet_archive_enabled: bool,
    /// Whether the optional Prowlarr provider is enabled.
    pub prowlarr_enabled: bool,
    /// Optional Prowlarr base URL.
    pub prowlarr_url: Option<String>,
    /// Whether the optional generic Torznab provider is enabled.
    pub torznab_enabled: bool,
    /// Optional generic Torznab endpoint URL.
    pub torznab_url: Option<String>,
}

fn capabilities_to_dto(capabilities: ProviderCapabilities) -> SearchProviderCapabilitiesDto {
    SearchProviderCapabilitiesDto {
        default_enabled: capabilities.default_enabled,
        configurable_url: capabilities.configurable_url,
        supports_connection_test: capabilities.supports_connection_test,
        api_key: match capabilities.api_key {
            ApiKeyPolicy::None => "none",
            ApiKeyPolicy::Optional => "optional",
            ApiKeyPolicy::Required => "required",
        }
        .to_owned(),
        fetches_torrent_bytes: capabilities.fetches_torrent_bytes,
    }
}

fn degraded_to_dto(degraded: &SearchDegradedIndexer) -> DegradedIndexerDto {
    DegradedIndexerDto {
        indexer_id: degraded.indexer_id,
        name: degraded.name.clone(),
        retry_after_secs: degraded.retry_after_secs,
    }
}

fn status_to_dto(status: &SearchProviderStatus) -> SearchProviderStatusDto {
    SearchProviderStatusDto {
        provider: status.provider.as_str().to_owned(),
        state: status.state.as_str().to_owned(),
        code: status.code.map(str::to_owned),
        reason: status.reason.map(str::to_owned),
        retry_after_secs: status.retry_after_secs,
        degraded: status.degraded.iter().map(degraded_to_dto).collect(),
        result_count: u32::try_from(status.result_count).unwrap_or(u32::MAX),
    }
}

fn result_to_dto(result: &SearchResult) -> SearchResultDto {
    SearchResultDto {
        provider: result.provider.as_str().to_owned(),
        result_id: result.result_id.clone(),
        title: result.title.clone(),
        info_hash: result.info_hash.map(InfoHash::to_hex),
        size_bytes: result.size_bytes,
        seeders: result.seeders,
        leechers: result.leechers,
        category_ids: result.category_ids.clone(),
        source_labels: result.source_labels.clone(),
        providers: result
            .providers
            .iter()
            .map(|provider| provider.as_str().to_owned())
            .collect(),
        published_unix_secs: result.published_unix_secs,
        is_magnet: result.is_magnet,
    }
}

/// Converts a search request DTO into the core request.
///
/// Provider filter tokens must be known provider identifiers.
pub fn search_request_from_dto(
    dto: SearchRequestDto,
) -> Result<swarm_core::SearchRequest, AppError> {
    let mut providers = Vec::with_capacity(dto.providers.len());
    for token in dto.providers {
        let provider = ProviderId::parse(token.trim())
            .ok_or_else(|| AppError::invalid_request("providers", "invalid"))?;
        if !providers.contains(&provider) {
            providers.push(provider);
        }
    }
    Ok(swarm_core::SearchRequest {
        query: dto.query,
        providers,
    })
}

/// Converts a core search response into its wire DTO.
#[must_use]
pub fn search_response_to_dto(response: &SearchResponse) -> SearchResponseDto {
    SearchResponseDto {
        query: response.query.clone(),
        releases: response.releases.iter().map(result_to_dto).collect(),
        providers: response.providers.iter().map(status_to_dto).collect(),
        partial: response.partial,
    }
}

/// Converts provider configuration and readiness into its wire DTO.
#[must_use]
pub fn search_provider_info_to_dto(info: &SearchProviderInfo) -> SearchProviderInfoDto {
    SearchProviderInfoDto {
        provider: info.provider.as_str().to_owned(),
        enabled: info.enabled,
        ready: info.ready,
        reason: info.reason.map(str::to_owned),
        key_configured: info.key_configured,
        capabilities: capabilities_to_dto(info.capabilities),
    }
}

/// Converts connection-test information into its wire DTO.
#[must_use]
pub fn connection_info_to_dto(info: &ConnectionInfo) -> ConnectionInfoDto {
    ConnectionInfoDto {
        app_name: info.app_name.clone(),
        instance_name: info.instance_name.clone(),
        version: info.version.clone(),
    }
}

/// Converts persisted search settings into their wire DTO.
#[must_use]
pub fn search_settings_to_dto(settings: &SearchSettings) -> SearchSettingsDto {
    SearchSettingsDto {
        torrents_csv_enabled: settings.torrents_csv_enabled,
        internet_archive_enabled: settings.internet_archive_enabled,
        prowlarr_enabled: settings.prowlarr_enabled,
        prowlarr_url: settings.prowlarr_url.clone(),
        torznab_enabled: settings.torznab_enabled,
        torznab_url: settings.torznab_url.clone(),
    }
}

fn normalized_optional_url(value: Option<String>) -> Option<String> {
    value
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
}

/// Parses search settings from their DTO, trimming optional URLs and mapping
/// blank URLs to `None`. URL validation happens in the core.
#[must_use]
pub fn search_settings_from_dto(dto: SearchSettingsDto) -> SearchSettings {
    SearchSettings {
        torrents_csv_enabled: dto.torrents_csv_enabled,
        internet_archive_enabled: dto.internet_archive_enabled,
        prowlarr_enabled: dto.prowlarr_enabled,
        prowlarr_url: normalized_optional_url(dto.prowlarr_url),
        torznab_enabled: dto.torznab_enabled,
        torznab_url: normalized_optional_url(dto.torznab_url),
    }
}

/// Parses a provider token from an IPC argument.
pub fn parse_provider(raw: &str) -> Result<ProviderId, AppError> {
    ProviderId::parse(raw.trim()).ok_or_else(|| AppError::invalid_request("provider", "invalid"))
}

fn search_message_key(code: &str) -> Option<&'static str> {
    match code {
        CODE_SEARCH_INVALID_QUERY => Some(MESSAGE_SEARCH_INVALID_QUERY),
        CODE_SEARCH_RATE_LIMITED => Some(MESSAGE_SEARCH_RATE_LIMITED),
        CODE_SEARCH_UNAVAILABLE => Some(MESSAGE_SEARCH_UNAVAILABLE),
        CODE_SEARCH_PROVIDER_FAILED => Some(MESSAGE_SEARCH_PROVIDER_FAILED),
        CODE_SEARCH_DOWNLOAD_FAILED => Some(MESSAGE_SEARCH_DOWNLOAD_FAILED),
        CODE_SEARCH_CANCELLED => Some(MESSAGE_SEARCH_CANCELLED),
        _ => None,
    }
}

pub(crate) fn invalid_query_error(rule: &str) -> AppError {
    AppError::new(CODE_SEARCH_INVALID_QUERY, MESSAGE_SEARCH_INVALID_QUERY)
        .with_detail("field", "query")
        .with_detail("rule", rule)
}

pub(crate) fn cancelled_error() -> AppError {
    AppError::new(CODE_SEARCH_CANCELLED, MESSAGE_SEARCH_CANCELLED)
}

pub(crate) fn provider_failed_error(
    provider: &str,
    code: &str,
    reason: &str,
    retry_after_secs: Option<u64>,
) -> AppError {
    let message_key = search_message_key(code).unwrap_or(MESSAGE_SEARCH_PROVIDER_FAILED);
    let mut error = AppError::new(code, message_key)
        .with_detail("provider", provider)
        .with_detail("reason", reason);
    if let Some(seconds) = retry_after_secs {
        error = error.with_detail("retry_after_secs", seconds.to_string());
    }
    error
}

pub(crate) fn download_failed_error(
    code: &str,
    reason: &str,
    retry_after_secs: Option<u64>,
) -> AppError {
    let message_key = search_message_key(code).unwrap_or(MESSAGE_SEARCH_DOWNLOAD_FAILED);
    let mut error = AppError::new(code, message_key).with_detail("reason", reason);
    if let Some(seconds) = retry_after_secs {
        error = error.with_detail("retry_after_secs", seconds.to_string());
    }
    error
}

pub(crate) fn secret_error(operation: &str, kind: &str) -> AppError {
    let message_key = if kind == "not_configured" {
        MESSAGE_SEARCH_KEY_MISSING
    } else {
        MESSAGE_SECRET_UNAVAILABLE
    };
    AppError::new(CODE_SECRET_UNAVAILABLE, message_key)
        .with_detail("operation", operation)
        .with_detail("reason", kind)
}

pub(crate) fn search_core_error(error: &CoreError) -> Option<AppError> {
    match error {
        CoreError::SearchInvalidQuery { rule } => Some(invalid_query_error(rule)),
        CoreError::SearchCancelled => Some(cancelled_error()),
        CoreError::SearchProviderFailed {
            provider,
            code,
            reason,
            retry_after_secs,
        } => Some(provider_failed_error(
            provider,
            code,
            reason,
            *retry_after_secs,
        )),
        CoreError::SearchDownloadFailed {
            code,
            reason,
            retry_after_secs,
        } => Some(download_failed_error(code, reason, *retry_after_secs)),
        CoreError::Secret { operation, kind } => Some(secret_error(operation, kind)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use swarm_core::{
        SEARCH_RESULT_CAP, SearchProviderState, SearchRequest, SearchResponse, SearchResult,
    };
    use swarm_domain::InfoHash;

    use super::*;
    use crate::torrent::core_error;

    #[test]
    fn search_request_dto_parses_and_dedupes_provider_tokens() {
        let request = search_request_from_dto(SearchRequestDto {
            query: "  ubuntu  ".to_owned(),
            providers: vec![
                "torznab".to_owned(),
                " internet_archive ".to_owned(),
                "torznab".to_owned(),
            ],
        })
        .expect("valid provider tokens");
        assert_eq!(
            request,
            SearchRequest {
                query: "  ubuntu  ".to_owned(),
                providers: vec![ProviderId::Torznab, ProviderId::InternetArchive],
            }
        );
        let error = search_request_from_dto(SearchRequestDto {
            query: "linux".to_owned(),
            providers: vec!["bittorrent".to_owned()],
        })
        .expect_err("unknown provider rejected");
        assert_eq!(error.code, "invalid_request");
        assert_eq!(
            error.details.get("field").map(String::as_str),
            Some("providers")
        );
        assert_eq!(
            error.details.get("rule").map(String::as_str),
            Some("invalid")
        );
    }

    #[test]
    fn search_settings_round_trip_and_trim_optional_urls() {
        let settings = SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: false,
            prowlarr_enabled: true,
            prowlarr_url: Some("https://prowlarr.example.test".to_owned()),
            torznab_enabled: true,
            torznab_url: Some("https://torznab.example.test/api".to_owned()),
        };
        let dto = search_settings_to_dto(&settings);
        assert_eq!(search_settings_from_dto(dto), settings);
        let blank = search_settings_from_dto(SearchSettingsDto {
            torrents_csv_enabled: false,
            internet_archive_enabled: true,
            prowlarr_enabled: false,
            prowlarr_url: Some("   ".to_owned()),
            torznab_enabled: false,
            torznab_url: Some("  https://torznab.example.test/api  ".to_owned()),
        });
        assert_eq!(blank.prowlarr_url, None);
        assert_eq!(
            blank.torznab_url.as_deref(),
            Some("https://torznab.example.test/api")
        );
    }

    #[allow(clippy::too_many_lines)]
    #[test]
    fn search_response_dto_converts_releases_statuses_and_never_includes_urls() {
        let hash = InfoHash::from_bytes([0xab; 20]);
        let response = SearchResponse {
            query: "ubuntu".to_owned(),
            releases: vec![SearchResult {
                provider: ProviderId::TorrentsCsv,
                result_id: "tcsv-0".to_owned(),
                title: "<img src=x onerror=alert(1)>".to_owned(),
                info_hash: Some(hash),
                size_bytes: Some(1_024),
                seeders: Some(12),
                leechers: Some(3),
                category_ids: vec![100, 201],
                source_labels: vec!["Torrents-CSV".to_owned()],
                providers: vec![ProviderId::InternetArchive, ProviderId::TorrentsCsv],
                published_unix_secs: Some(1_700_000_000),
                is_magnet: true,
            }],
            providers: vec![
                SearchProviderStatus {
                    provider: ProviderId::InternetArchive,
                    state: SearchProviderState::Failed,
                    code: Some(CODE_SEARCH_RATE_LIMITED),
                    reason: Some("rate_limited"),
                    retry_after_secs: Some(30),
                    degraded: Vec::new(),
                    result_count: 0,
                },
                SearchProviderStatus {
                    provider: ProviderId::Prowlarr,
                    state: SearchProviderState::Partial,
                    code: None,
                    reason: None,
                    retry_after_secs: Some(15),
                    degraded: vec![SearchDegradedIndexer {
                        indexer_id: 7,
                        name: Some("Indexer A".to_owned()),
                        retry_after_secs: Some(15),
                    }],
                    result_count: 1,
                },
                SearchProviderStatus {
                    provider: ProviderId::TorrentsCsv,
                    state: SearchProviderState::Ok,
                    code: None,
                    reason: None,
                    retry_after_secs: None,
                    degraded: Vec::new(),
                    result_count: SEARCH_RESULT_CAP,
                },
            ],
            partial: true,
        };
        let dto = search_response_to_dto(&response);
        let serialized = serde_json::to_value(&dto).expect("serialize response");
        assert_eq!(
            serialized,
            json!({
                "query": "ubuntu",
                "partial": true,
                "releases": [{
                    "provider": "torrents_csv",
                    "resultId": "tcsv-0",
                    "title": "<img src=x onerror=alert(1)>",
                    "infoHash": hash.to_hex(),
                    "sizeBytes": 1_024,
                    "seeders": 12,
                    "leechers": 3,
                    "categoryIds": [100, 201],
                    "sourceLabels": ["Torrents-CSV"],
                    "providers": ["internet_archive", "torrents_csv"],
                    "publishedUnixSecs": 1_700_000_000_i64,
                    "isMagnet": true
                }],
                "providers": [
                    {
                        "provider": "internet_archive",
                        "state": "failed",
                        "code": "search_rate_limited",
                        "reason": "rate_limited",
                        "retryAfterSecs": 30,
                        "degraded": [],
                        "resultCount": 0
                    },
                    {
                        "provider": "prowlarr",
                        "state": "partial",
                        "code": null,
                        "reason": null,
                        "retryAfterSecs": 15,
                        "degraded": [{
                            "indexerId": 7,
                            "name": "Indexer A",
                            "retryAfterSecs": 15
                        }],
                        "resultCount": 1
                    },
                    {
                        "provider": "torrents_csv",
                        "state": "ok",
                        "code": null,
                        "reason": null,
                        "retryAfterSecs": null,
                        "degraded": [],
                        "resultCount": 200
                    }
                ]
            })
        );
        assert!(!serialized.to_string().contains("magnet:?"));
    }

    #[test]
    fn provider_info_capabilities_are_exposed_without_secrets() {
        let infos = [
            ProviderId::TorrentsCsv,
            ProviderId::InternetArchive,
            ProviderId::Prowlarr,
            ProviderId::Torznab,
        ]
        .map(|provider| {
            search_provider_info_to_dto(&SearchProviderInfo {
                provider,
                enabled: provider == ProviderId::Prowlarr,
                ready: false,
                reason: Some("api_key_missing"),
                key_configured: false,
                capabilities: ProviderCapabilities::of(provider),
            })
        });
        let serialized = serde_json::to_value(&infos).expect("serialize providers");
        assert_eq!(
            serialized,
            json!([
                {
                    "provider": "torrents_csv",
                    "enabled": false,
                    "ready": false,
                    "reason": "api_key_missing",
                    "keyConfigured": false,
                    "capabilities": {
                        "defaultEnabled": false,
                        "configurableUrl": false,
                        "supportsConnectionTest": false,
                        "apiKey": "none",
                        "fetchesTorrentBytes": false
                    }
                },
                {
                    "provider": "internet_archive",
                    "enabled": false,
                    "ready": false,
                    "reason": "api_key_missing",
                    "keyConfigured": false,
                    "capabilities": {
                        "defaultEnabled": true,
                        "configurableUrl": false,
                        "supportsConnectionTest": false,
                        "apiKey": "none",
                        "fetchesTorrentBytes": true
                    }
                },
                {
                    "provider": "prowlarr",
                    "enabled": true,
                    "ready": false,
                    "reason": "api_key_missing",
                    "keyConfigured": false,
                    "capabilities": {
                        "defaultEnabled": false,
                        "configurableUrl": true,
                        "supportsConnectionTest": true,
                        "apiKey": "required",
                        "fetchesTorrentBytes": true
                    }
                },
                {
                    "provider": "torznab",
                    "enabled": false,
                    "ready": false,
                    "reason": "api_key_missing",
                    "keyConfigured": false,
                    "capabilities": {
                        "defaultEnabled": false,
                        "configurableUrl": true,
                        "supportsConnectionTest": true,
                        "apiKey": "optional",
                        "fetchesTorrentBytes": true
                    }
                }
            ])
        );
    }

    #[test]
    fn connection_info_dto_carries_only_sanitized_metadata() {
        let dto = connection_info_to_dto(&ConnectionInfo {
            app_name: Some("Prowlarr".to_owned()),
            version: Some("1.30.0".to_owned()),
            instance_name: Some("swarm".to_owned()),
        });
        assert_eq!(
            dto,
            ConnectionInfoDto {
                app_name: Some("Prowlarr".to_owned()),
                version: Some("1.30.0".to_owned()),
                instance_name: Some("swarm".to_owned()),
            }
        );
    }

    #[allow(clippy::too_many_lines)]
    #[test]
    fn search_core_errors_map_to_stable_codes_message_keys_and_details() {
        let invalid = core_error(&CoreError::SearchInvalidQuery { rule: "too_long" });
        assert_eq!(invalid.code, CODE_SEARCH_INVALID_QUERY);
        assert_eq!(invalid.message_key, MESSAGE_SEARCH_INVALID_QUERY);
        assert_eq!(
            invalid.details.get("field").map(String::as_str),
            Some("query")
        );
        assert_eq!(
            invalid.details.get("rule").map(String::as_str),
            Some("too_long")
        );

        let cancelled = core_error(&CoreError::SearchCancelled);
        assert_eq!(cancelled.code, CODE_SEARCH_CANCELLED);
        assert_eq!(cancelled.message_key, MESSAGE_SEARCH_CANCELLED);

        let provider_failed = core_error(&CoreError::SearchProviderFailed {
            provider: "prowlarr",
            code: CODE_SEARCH_RATE_LIMITED,
            reason: "rate_limited",
            retry_after_secs: Some(45),
        });
        assert_eq!(provider_failed.code, CODE_SEARCH_RATE_LIMITED);
        assert_eq!(provider_failed.message_key, MESSAGE_SEARCH_RATE_LIMITED);
        assert_eq!(
            provider_failed.details.get("provider").map(String::as_str),
            Some("prowlarr")
        );
        assert_eq!(
            provider_failed.details.get("reason").map(String::as_str),
            Some("rate_limited")
        );
        assert_eq!(
            provider_failed
                .details
                .get("retry_after_secs")
                .map(String::as_str),
            Some("45")
        );

        let provider_failed = core_error(&CoreError::SearchProviderFailed {
            provider: "torznab",
            code: CODE_SEARCH_UNAVAILABLE,
            reason: "network_policy",
            retry_after_secs: None,
        });
        assert_eq!(provider_failed.code, CODE_SEARCH_UNAVAILABLE);
        assert_eq!(provider_failed.message_key, MESSAGE_SEARCH_UNAVAILABLE);
        assert!(!provider_failed.details.contains_key("retry_after_secs"));

        let unknown_provider_code = core_error(&CoreError::SearchProviderFailed {
            provider: "torznab",
            code: "future_code",
            reason: "future_reason",
            retry_after_secs: None,
        });
        assert_eq!(
            unknown_provider_code.message_key,
            MESSAGE_SEARCH_PROVIDER_FAILED
        );

        let download_failed = core_error(&CoreError::SearchDownloadFailed {
            code: CODE_SEARCH_RATE_LIMITED,
            reason: "rate_limited",
            retry_after_secs: Some(30),
        });
        assert_eq!(download_failed.code, CODE_SEARCH_RATE_LIMITED);
        assert_eq!(download_failed.message_key, MESSAGE_SEARCH_RATE_LIMITED);
        assert_eq!(
            download_failed.details.get("reason").map(String::as_str),
            Some("rate_limited")
        );
        assert_eq!(
            download_failed
                .details
                .get("retry_after_secs")
                .map(String::as_str),
            Some("30")
        );

        let not_found = core_error(&CoreError::SearchDownloadFailed {
            code: CODE_SEARCH_DOWNLOAD_FAILED,
            reason: "result_not_found",
            retry_after_secs: None,
        });
        assert_eq!(not_found.code, CODE_SEARCH_DOWNLOAD_FAILED);
        assert_eq!(not_found.message_key, MESSAGE_SEARCH_DOWNLOAD_FAILED);

        let unknown_download_code = core_error(&CoreError::SearchDownloadFailed {
            code: "future_download_code",
            reason: "future",
            retry_after_secs: None,
        });
        assert_eq!(
            unknown_download_code.message_key,
            MESSAGE_SEARCH_DOWNLOAD_FAILED
        );

        let key_missing = core_error(&CoreError::Secret {
            operation: "load",
            kind: "not_configured",
        });
        assert_eq!(key_missing.code, CODE_SECRET_UNAVAILABLE);
        assert_eq!(key_missing.message_key, MESSAGE_SEARCH_KEY_MISSING);
        assert_eq!(
            key_missing.details.get("operation").map(String::as_str),
            Some("load")
        );
        assert_eq!(
            key_missing.details.get("reason").map(String::as_str),
            Some("not_configured")
        );

        let secret_failed = core_error(&CoreError::Secret {
            operation: "store",
            kind: "access_denied",
        });
        assert_eq!(secret_failed.code, CODE_SECRET_UNAVAILABLE);
        assert_eq!(secret_failed.message_key, MESSAGE_SECRET_UNAVAILABLE);
        assert_eq!(
            secret_failed.details.get("reason").map(String::as_str),
            Some("access_denied")
        );
    }

    #[test]
    fn settings_core_error_maps_to_secret_unavailable_without_echoing_values() {
        let error = core_error(&CoreError::Secret {
            operation: "load",
            kind: "unavailable",
        });
        let json = serde_json::to_string(&error).expect("serialize error");
        assert!(json.contains("\"code\":\"secret_unavailable\""));
        assert!(json.contains("\"operation\":\"load\""));
        assert!(!json.contains("api_key"));
    }
}
