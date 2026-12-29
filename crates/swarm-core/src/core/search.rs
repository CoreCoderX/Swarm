//! Search orchestration inside the core actor handle.
//!
//! The core owns provider configuration, active-result storage, secret
//! lookups and download resolution. Provider clients stay in `swarm-search`;
//! every release and download is validated there before the core sees it.
//! Important invariants:
//!
//! - only validated releases from the latest completed search can be
//!   downloaded; callers pass an opaque `(provider, result_id)` pair, never a
//!   URL or magnet;
//! - results are deduplicated by validated infohash and capped in memory;
//! - starting a search cancels and supersedes any in-flight search, and a
//!   superseded or cancelled search returns [`CoreError::SearchCancelled`]
//!   without replacing the active result set;
//! - API keys are read from `SecretStore` per operation and never reach
//!   settings, errors, logs or IPC payloads.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use swarm_domain::{InfoHash, Secret};
use swarm_engine::TorrentSource;
use swarm_search::{
    ApiKey, ApiKeyPolicy, CODE_SEARCH_DOWNLOAD_FAILED, CODE_SEARCH_UNAVAILABLE, ConnectionInfo,
    DegradedIndexer, InternetArchiveProvider, ProviderCapabilities, ProviderError, ProviderId,
    ProviderSearchRequest, ProviderSearchResult, ProwlarrProvider, SearchDownload, SearchNetwork,
    SearchProvider, SearchRelease, TorrentsCsvProvider, TorznabProvider,
};
use swarm_store::{SecretError, SecretKey, SecretStore, validate_secret_value};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use super::{AddTorrentRequest, Command, Core, CoreError};
use crate::events::TorrentSnapshot;
use crate::settings::{AppSettings, NetworkSettings, SearchSettings};

/// Secret-store key for the optional Prowlarr API key.
pub const PROWLARR_API_KEY_SECRET: &str = "prowlarr.api_key";
/// Secret-store key for the optional Torznab API key.
pub const TORZNAB_API_KEY_SECRET: &str = "torznab.api_key";

/// Maximum number of aggregated search results returned and stored.
pub const SEARCH_RESULT_CAP: usize = 200;

/// Per-provider search result limit requested by the core.
pub const SEARCH_PROVIDER_LIMIT: u32 = 50;

/// Maximum number of merged source labels kept on one result.
const MAX_SOURCE_LABELS: usize = 8;

/// Returns the stable provider token used in settings and diagnostics.
fn configured_url(settings: &SearchSettings, provider: ProviderId) -> Option<&str> {
    match provider {
        ProviderId::Prowlarr => settings.prowlarr_url.as_deref(),
        ProviderId::Torznab => settings.torznab_url.as_deref(),
        ProviderId::TorrentsCsv | ProviderId::InternetArchive => None,
    }
}

/// Returns whether a provider is enabled in persisted settings.
fn provider_enabled(settings: &SearchSettings, provider: ProviderId) -> bool {
    match provider {
        ProviderId::TorrentsCsv => settings.torrents_csv_enabled,
        ProviderId::InternetArchive => settings.internet_archive_enabled,
        ProviderId::Prowlarr => settings.prowlarr_enabled,
        ProviderId::Torznab => settings.torznab_enabled,
    }
}

/// Outcome state for one provider during a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchProviderState {
    /// Provider answered without degraded indexers.
    Ok,
    /// Provider answered while some indexers were degraded or blocked.
    Partial,
    /// Provider failed with a typed error.
    Failed,
    /// Provider is disabled in settings or excluded by the request filter.
    Disabled,
    /// Provider is enabled but missing configuration or a required secret.
    NotConfigured,
}

impl SearchProviderState {
    /// Returns the stable snake_case token used by IPC and logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Partial => "partial",
            Self::Failed => "failed",
            Self::Disabled => "disabled",
            Self::NotConfigured => "not_configured",
        }
    }
}

/// One degraded indexer reported during a partial provider result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchDegradedIndexer {
    /// Provider-side indexer identifier.
    pub indexer_id: i64,
    /// Sanitized indexer name when available.
    pub name: Option<String>,
    /// Remaining backoff in seconds when known.
    pub retry_after_secs: Option<u64>,
}

impl From<DegradedIndexer> for SearchDegradedIndexer {
    fn from(indexer: DegradedIndexer) -> Self {
        Self {
            indexer_id: indexer.indexer_id,
            name: indexer.name,
            retry_after_secs: indexer.retry_after_secs,
        }
    }
}

/// Outcome of one provider within a search response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchProviderStatus {
    /// Provider identifier.
    pub provider: ProviderId,
    /// Outcome state.
    pub state: SearchProviderState,
    /// Stable search error code when `state` is `failed`.
    pub code: Option<&'static str>,
    /// Stable reason token (configuration reason, error reason, or `None`).
    pub reason: Option<&'static str>,
    /// Server-requested retry delay in seconds when known.
    pub retry_after_secs: Option<u64>,
    /// Degraded indexers when `state` is `partial`.
    pub degraded: Vec<SearchDegradedIndexer>,
    /// Number of raw releases this provider returned before deduplication.
    pub result_count: usize,
}

impl SearchProviderStatus {
    fn simple(
        provider: ProviderId,
        state: SearchProviderState,
        reason: Option<&'static str>,
    ) -> Self {
        Self {
            provider,
            state,
            code: None,
            reason,
            retry_after_secs: None,
            degraded: Vec::new(),
            result_count: 0,
        }
    }
}

/// One deduplicated search result rendered by the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    /// Representative provider holding the opaque result id used for download.
    pub provider: ProviderId,
    /// Opaque provider-scoped result identifier.
    pub result_id: String,
    /// Sanitized title text (never markup).
    pub title: String,
    /// Validated v1 info hash when the provider supplied one.
    pub info_hash: Option<InfoHash>,
    /// Validated release size in bytes.
    pub size_bytes: Option<u64>,
    /// Optional seeder count.
    pub seeders: Option<u32>,
    /// Optional leecher count.
    pub leechers: Option<u32>,
    /// Validated category identifiers.
    pub category_ids: Vec<i32>,
    /// Merged source/indexer labels, representative first.
    pub source_labels: Vec<String>,
    /// Providers that returned this infohash, in discovery order.
    pub providers: Vec<ProviderId>,
    /// Publication time as Unix seconds when available.
    pub published_unix_secs: Option<i64>,
    /// Whether the download resolves to a magnet without fetching bytes.
    pub is_magnet: bool,
}

/// Request for an aggregate search across enabled providers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchRequest {
    /// Raw query text; validated and trimmed by the core.
    pub query: String,
    /// Provider filter; empty searches every enabled provider.
    pub providers: Vec<ProviderId>,
}

/// Aggregated search response with per-provider outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResponse {
    /// Validated, trimmed query text.
    pub query: String,
    /// Deduplicated releases capped at [`SEARCH_RESULT_CAP`].
    pub releases: Vec<SearchResult>,
    /// Per-provider outcomes in stable provider order.
    pub providers: Vec<SearchProviderStatus>,
    /// Whether any provider failed or returned a partial result.
    pub partial: bool,
}

/// Provider configuration and readiness reported to settings and search UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchProviderInfo {
    /// Provider identifier.
    pub provider: ProviderId,
    /// Whether the provider is enabled in persisted settings.
    pub enabled: bool,
    /// Whether the provider has everything needed to run a search right now.
    pub ready: bool,
    /// Configuration reason when `ready` is false and `enabled` is true.
    pub reason: Option<&'static str>,
    /// Whether an API key entry is currently stored for a keyed provider.
    pub key_configured: bool,
    /// Static provider capabilities.
    pub capabilities: ProviderCapabilities,
}

/// Outcome of resolving one provider implementation.
enum ProviderResolution {
    Ready(Arc<dyn SearchProvider>),
    NotConfigured(&'static str),
    Failed {
        code: &'static str,
        reason: &'static str,
    },
}

/// Input passed to a [`ProviderFactory`] to construct one provider client.
pub(crate) struct ProviderBuildInput<'a> {
    /// Validated configured base URL for configurable providers.
    pub url: Option<&'a str>,
    /// API key loaded for this operation, when required or present.
    pub api_key: Option<ApiKey>,
    /// Current network policy snapshot.
    pub network: &'a NetworkSettings,
}

/// Failure while constructing a provider client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProviderBuildError {
    /// Required configuration or a secret is missing.
    NotConfigured(&'static str),
    /// The provider client could not be built (for example proxy policy).
    Failed {
        code: &'static str,
        reason: &'static str,
    },
}

/// Seam that constructs provider clients from validated configuration.
pub(crate) trait ProviderFactory: Send + Sync {
    fn build(
        &self,
        provider: ProviderId,
        input: ProviderBuildInput<'_>,
    ) -> Result<Arc<dyn SearchProvider>, ProviderBuildError>;
}

/// Production provider factory using the fail-closed `swarm-search` clients.
pub(crate) struct ProductionProviderFactory;

impl ProviderFactory for ProductionProviderFactory {
    fn build(
        &self,
        provider: ProviderId,
        input: ProviderBuildInput<'_>,
    ) -> Result<Arc<dyn SearchProvider>, ProviderBuildError> {
        let network = SearchNetwork {
            proxy_url: input.network.proxy_url.clone(),
            bind_device_name: input.network.bind_device_name.clone(),
        };
        let built: Arc<dyn SearchProvider> = match provider {
            ProviderId::TorrentsCsv => Arc::new(
                TorrentsCsvProvider::new(&network).map_err(|error| provider_build_error(&error))?,
            ),
            ProviderId::InternetArchive => Arc::new(
                InternetArchiveProvider::new(&network)
                    .map_err(|error| provider_build_error(&error))?,
            ),
            ProviderId::Prowlarr => {
                let Some(url) = input.url else {
                    return Err(ProviderBuildError::NotConfigured("url_missing"));
                };
                let Some(key) = input.api_key else {
                    return Err(ProviderBuildError::NotConfigured("api_key_missing"));
                };
                Arc::new(ProwlarrProvider::new(url, key, &network).map_err(|error| {
                    ProviderBuildError::Failed {
                        code: CODE_SEARCH_UNAVAILABLE,
                        reason: error.rule,
                    }
                })?)
            }
            ProviderId::Torznab => {
                let Some(url) = input.url else {
                    return Err(ProviderBuildError::NotConfigured("url_missing"));
                };
                Arc::new(
                    TorznabProvider::new(url, input.api_key, &network).map_err(|error| {
                        ProviderBuildError::Failed {
                            code: CODE_SEARCH_UNAVAILABLE,
                            reason: error.rule,
                        }
                    })?,
                )
            }
        };
        Ok(built)
    }
}

fn provider_build_error(error: &ProviderError) -> ProviderBuildError {
    ProviderBuildError::Failed {
        code: error.kind.code(),
        reason: error.reason,
    }
}

/// Result of loading an API key for a provider.
enum KeyState {
    /// No key entry exists in a configured secret store.
    Missing,
    /// No secret store was injected into the core.
    NoStore,
    /// A validated key is available for this operation.
    Present(ApiKey),
    /// The secret store failed; the operation must fail closed.
    Unavailable(&'static str),
}

fn secret_key(provider: ProviderId) -> Option<SecretKey> {
    let raw = match provider {
        ProviderId::Prowlarr => PROWLARR_API_KEY_SECRET,
        ProviderId::Torznab => TORZNAB_API_KEY_SECRET,
        ProviderId::TorrentsCsv | ProviderId::InternetArchive => return None,
    };
    SecretKey::new(raw).ok()
}

async fn load_key(provider: ProviderId, secrets: Option<&Arc<dyn SecretStore>>) -> KeyState {
    let Some(store) = secrets else {
        return KeyState::NoStore;
    };
    let Some(key) = secret_key(provider) else {
        return KeyState::Unavailable("key_invalid");
    };
    match store.load(&key).await {
        Ok(None) => KeyState::Missing,
        Ok(Some(secret)) => match ApiKey::new(secret.expose_secret()) {
            Ok(api_key) => KeyState::Present(api_key),
            Err(_) => KeyState::Missing,
        },
        Err(error) => KeyState::Unavailable(secret_error_kind(&error)),
    }
}

fn secret_error_kind(error: &SecretError) -> &'static str {
    match error {
        SecretError::InvalidValue { .. } => "invalid_value",
        SecretError::AccessDenied { .. } => "access_denied",
        SecretError::CorruptEntry { .. } => "corrupt_entry",
        SecretError::Ambiguous { .. } => "ambiguous",
        SecretError::Unsupported { .. } => "unsupported",
        SecretError::Task { .. } => "task",
        _ => "unavailable",
    }
}

async fn resolve_provider(
    factory: &dyn ProviderFactory,
    provider: ProviderId,
    settings: &SearchSettings,
    network: &NetworkSettings,
    secrets: Option<&Arc<dyn SecretStore>>,
) -> ProviderResolution {
    let configured = configured_url(settings, provider);
    let (url, api_key) = match provider {
        ProviderId::TorrentsCsv | ProviderId::InternetArchive => (None, None),
        ProviderId::Prowlarr => {
            let Some(url) = configured else {
                return ProviderResolution::NotConfigured("url_missing");
            };
            match load_key(provider, secrets).await {
                KeyState::Present(key) => (Some(url), Some(key)),
                KeyState::Missing => return ProviderResolution::NotConfigured("api_key_missing"),
                KeyState::NoStore | KeyState::Unavailable(_) => {
                    return ProviderResolution::NotConfigured("secret_unavailable");
                }
            }
        }
        ProviderId::Torznab => {
            let Some(url) = configured else {
                return ProviderResolution::NotConfigured("url_missing");
            };
            match load_key(provider, secrets).await {
                KeyState::Present(key) => (Some(url), Some(key)),
                KeyState::Missing | KeyState::NoStore => (Some(url), None),
                KeyState::Unavailable(_) => {
                    return ProviderResolution::NotConfigured("secret_unavailable");
                }
            }
        }
    };
    match factory.build(
        provider,
        ProviderBuildInput {
            url,
            api_key,
            network,
        },
    ) {
        Ok(client) => ProviderResolution::Ready(client),
        Err(ProviderBuildError::NotConfigured(reason)) => ProviderResolution::NotConfigured(reason),
        Err(ProviderBuildError::Failed { code, reason }) => {
            ProviderResolution::Failed { code, reason }
        }
    }
}

/// State of the active result set and search generation.
struct SearchHubState {
    generation: u64,
    current: Option<CancellationToken>,
    active: BTreeMap<(ProviderId, String), SearchRelease>,
}

/// Bounded active-result store shared across core search operations.
pub(crate) struct SearchHub {
    state: Mutex<SearchHubState>,
}

impl SearchHub {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(SearchHubState {
                generation: 0,
                current: None,
                active: BTreeMap::new(),
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SearchHubState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a new search generation, cancelling and superseding any active
    /// search and clearing the previous active results.
    fn begin(&self, parent: &CancellationToken) -> (u64, CancellationToken) {
        let mut state = self.lock();
        state.generation = state.generation.wrapping_add(1);
        if let Some(previous) = state.current.take() {
            previous.cancel();
        }
        state.active.clear();
        let token = parent.child_token();
        state.current = Some(token.clone());
        (state.generation, token)
    }

    /// Cancels the active search, if any, and clears the active results.
    pub(crate) fn cancel(&self) {
        let mut state = self.lock();
        state.generation = state.generation.wrapping_add(1);
        if let Some(previous) = state.current.take() {
            previous.cancel();
        }
        state.active.clear();
    }

    /// Stores the completed result set only when this generation is still the
    /// active, uncancelled search.
    fn complete(
        &self,
        generation: u64,
        token: &CancellationToken,
        releases: BTreeMap<(ProviderId, String), SearchRelease>,
    ) -> Result<(), CoreError> {
        let mut state = self.lock();
        if state.generation != generation || token.is_cancelled() {
            return Err(CoreError::SearchCancelled);
        }
        state.active = releases;
        state.current = None;
        Ok(())
    }

    /// Looks up a validated release from the latest completed search.
    fn lookup(&self, provider: ProviderId, result_id: &str) -> Option<SearchRelease> {
        self.lock()
            .active
            .get(&(provider, result_id.to_owned()))
            .cloned()
    }
}

struct MergedRelease {
    release: SearchRelease,
    providers: Vec<ProviderId>,
    source_labels: Vec<String>,
}

impl MergedRelease {
    fn into_result(self) -> SearchResult {
        let release = self.release;
        let is_magnet = release.is_magnet();
        SearchResult {
            provider: release.provider,
            result_id: release.result_id,
            title: release.title,
            info_hash: release.info_hash,
            size_bytes: release.size_bytes,
            seeders: release.seeders,
            leechers: release.leechers,
            category_ids: release.category_ids,
            source_labels: self.source_labels,
            providers: self.providers,
            published_unix_secs: release.published_unix_secs,
            is_magnet,
        }
    }
}

fn seeders_value(seeders: Option<u32>) -> u32 {
    seeders.unwrap_or(0)
}

fn push_unique<T: PartialEq>(values: &mut Vec<T>, value: T) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn merge_source_label(labels: &mut Vec<String>, label: String, representative: bool) {
    if representative {
        labels.retain(|existing| *existing != label);
        if labels.len() >= MAX_SOURCE_LABELS {
            labels.truncate(MAX_SOURCE_LABELS - 1);
        }
        labels.insert(0, label);
    } else if labels.len() < MAX_SOURCE_LABELS {
        push_unique(labels, label);
    }
}

/// Deduplicates releases by validated infohash, keeping the most-seeded entry
/// as representative, merging provider/source labels and capping the output.
/// Releases without an infohash are never merged.
fn merge_release_entries(releases: Vec<SearchRelease>) -> Vec<MergedRelease> {
    let mut entries: Vec<MergedRelease> = Vec::new();
    let mut by_hash: BTreeMap<InfoHash, usize> = BTreeMap::new();
    for release in releases {
        if let Some(hash) = release.info_hash {
            if let Some(index) = by_hash.get(&hash).copied() {
                if let Some(entry) = entries.get_mut(index) {
                    let replaces =
                        seeders_value(release.seeders) > seeders_value(entry.release.seeders);
                    push_unique(&mut entry.providers, release.provider);
                    if let Some(label) = release.source_label.clone() {
                        merge_source_label(&mut entry.source_labels, label, replaces);
                    }
                    if replaces {
                        entry.release = release;
                    }
                }
                continue;
            }
            by_hash.insert(hash, entries.len());
        }
        let providers = vec![release.provider];
        let source_labels = release.source_label.iter().cloned().collect();
        entries.push(MergedRelease {
            release,
            providers,
            source_labels,
        });
    }
    entries.truncate(SEARCH_RESULT_CAP);
    entries
}

type SearchTaskOutcome = (ProviderId, Result<ProviderSearchResult, ProviderError>);

async fn spawn_provider_searches(
    factory: &dyn ProviderFactory,
    secrets: Option<&Arc<dyn SecretStore>>,
    settings: &AppSettings,
    scope: &[ProviderId],
    query: &str,
    token: &CancellationToken,
    tasks: &mut JoinSet<SearchTaskOutcome>,
) -> (Vec<ProviderId>, BTreeMap<ProviderId, SearchProviderStatus>) {
    let mut spawned = Vec::new();
    let mut waiting: BTreeMap<ProviderId, SearchProviderStatus> = BTreeMap::new();
    for &provider in scope {
        if !provider_enabled(&settings.search, provider) {
            waiting.insert(
                provider,
                SearchProviderStatus::simple(provider, SearchProviderState::Disabled, None),
            );
            continue;
        }
        match resolve_provider(
            factory,
            provider,
            &settings.search,
            &settings.network,
            secrets,
        )
        .await
        {
            ProviderResolution::Ready(client) => {
                spawned.push(provider);
                let provider_request = ProviderSearchRequest {
                    query: query.to_owned(),
                    limit: SEARCH_PROVIDER_LIMIT,
                };
                let task_cancel = token.clone();
                tasks.spawn(async move {
                    let result = client.search(provider_request, &task_cancel).await;
                    (provider, result)
                });
            }
            ProviderResolution::NotConfigured(reason) => {
                waiting.insert(
                    provider,
                    SearchProviderStatus::simple(
                        provider,
                        SearchProviderState::NotConfigured,
                        Some(reason),
                    ),
                );
            }
            ProviderResolution::Failed { code, reason } => {
                waiting.insert(
                    provider,
                    SearchProviderStatus {
                        provider,
                        state: SearchProviderState::Failed,
                        code: Some(code),
                        reason: Some(reason),
                        retry_after_secs: None,
                        degraded: Vec::new(),
                        result_count: 0,
                    },
                );
            }
        }
    }
    (spawned, waiting)
}

async fn collect_search_tasks(
    tasks: &mut JoinSet<SearchTaskOutcome>,
    token: &CancellationToken,
) -> Result<BTreeMap<ProviderId, Result<ProviderSearchResult, ProviderError>>, CoreError> {
    let mut task_results = BTreeMap::new();
    loop {
        tokio::select! {
            biased;
            () = token.cancelled() => return Err(CoreError::SearchCancelled),
            joined = tasks.join_next() => {
                let Some(joined) = joined else { break; };
                let Ok((provider, result)) = joined else {
                    if token.is_cancelled() {
                        return Err(CoreError::SearchCancelled);
                    }
                    return Err(CoreError::Task { operation: "search" });
                };
                task_results.insert(provider, result);
            }
        }
    }
    Ok(task_results)
}

fn status_from_task(
    provider: ProviderId,
    outcome: Result<ProviderSearchResult, ProviderError>,
    token: &CancellationToken,
) -> Result<(SearchProviderStatus, Vec<SearchRelease>), CoreError> {
    match outcome {
        Ok(result) => {
            let result_count = result.releases.len();
            let status = if result.degraded.is_empty() {
                SearchProviderStatus {
                    provider,
                    state: SearchProviderState::Ok,
                    code: None,
                    reason: None,
                    retry_after_secs: None,
                    degraded: Vec::new(),
                    result_count,
                }
            } else {
                let retry_after_secs = result
                    .degraded
                    .iter()
                    .filter_map(|indexer| indexer.retry_after_secs)
                    .max();
                SearchProviderStatus {
                    provider,
                    state: SearchProviderState::Partial,
                    code: None,
                    reason: None,
                    retry_after_secs,
                    degraded: result
                        .degraded
                        .into_iter()
                        .map(SearchDegradedIndexer::from)
                        .collect(),
                    result_count,
                }
            };
            Ok((status, result.releases))
        }
        Err(error) => {
            if token.is_cancelled() {
                return Err(CoreError::SearchCancelled);
            }
            Ok((
                SearchProviderStatus {
                    provider,
                    state: SearchProviderState::Failed,
                    code: Some(error.code()),
                    reason: Some(error.reason),
                    retry_after_secs: error.retry_after_secs,
                    degraded: Vec::new(),
                    result_count: 0,
                },
                Vec::new(),
            ))
        }
    }
}

fn assemble_provider_results(
    scope: &[ProviderId],
    spawned: &[ProviderId],
    mut task_results: BTreeMap<ProviderId, Result<ProviderSearchResult, ProviderError>>,
    mut waiting: BTreeMap<ProviderId, SearchProviderStatus>,
    token: &CancellationToken,
) -> Result<(Vec<SearchProviderStatus>, Vec<SearchRelease>), CoreError> {
    let mut statuses = Vec::with_capacity(scope.len());
    let mut releases = Vec::new();
    for &provider in scope {
        if spawned.contains(&provider) {
            let Some(outcome) = task_results.remove(&provider) else {
                return Err(CoreError::Task {
                    operation: "search",
                });
            };
            let (status, mut produced) = status_from_task(provider, outcome, token)?;
            statuses.push(status);
            releases.append(&mut produced);
        } else if let Some(status) = waiting.remove(&provider) {
            statuses.push(status);
        } else {
            return Err(CoreError::Task {
                operation: "search",
            });
        }
    }
    Ok((statuses, releases))
}

impl Core {
    /// Persists search provider settings (provider URLs and toggles).
    pub async fn set_search_settings(
        &self,
        search: SearchSettings,
    ) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetSearchSettings { search, reply })
            .await
    }

    /// Cancels the in-flight search, if any.
    pub fn cancel_search(&self) -> Result<(), CoreError> {
        if self.cancel.is_cancelled() {
            return Err(CoreError::Unavailable);
        }
        self.search.cancel();
        Ok(())
    }

    /// Returns configuration and readiness for every provider in stable order.
    pub async fn search_providers(&self) -> Result<Vec<SearchProviderInfo>, CoreError> {
        let settings = self.settings().await?;
        let mut infos = Vec::with_capacity(ProviderId::ALL.len());
        for provider in ProviderId::ALL {
            let capabilities = ProviderCapabilities::of(provider);
            let enabled = provider_enabled(&settings.search, provider);
            let mut ready = enabled;
            let mut reason = None;
            let mut key_configured = false;
            if enabled {
                if capabilities.configurable_url
                    && configured_url(&settings.search, provider).is_none()
                {
                    ready = false;
                    reason = Some("url_missing");
                } else {
                    match capabilities.api_key {
                        ApiKeyPolicy::None => {}
                        ApiKeyPolicy::Optional | ApiKeyPolicy::Required => {
                            let state = load_key(provider, self.secrets.as_ref()).await;
                            key_configured = matches!(state, KeyState::Present(_));
                            match (capabilities.api_key, state) {
                                (ApiKeyPolicy::Required, KeyState::Missing) => {
                                    ready = false;
                                    reason = Some("api_key_missing");
                                }
                                (ApiKeyPolicy::Required, KeyState::NoStore)
                                | (_, KeyState::Unavailable(_)) => {
                                    ready = false;
                                    reason = Some("secret_unavailable");
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            infos.push(SearchProviderInfo {
                provider,
                enabled,
                ready,
                reason,
                key_configured,
                capabilities,
            });
        }
        Ok(infos)
    }

    /// Runs an aggregate search across enabled providers, cancelling any
    /// search already in flight.
    pub async fn search(&self, request: SearchRequest) -> Result<SearchResponse, CoreError> {
        if self.cancel.is_cancelled() {
            return Err(CoreError::Unavailable);
        }
        let query = swarm_search::validate_query(&request.query)
            .map_err(|error| CoreError::SearchInvalidQuery { rule: error.reason })?;
        let filter: BTreeSet<ProviderId> = request.providers.iter().copied().collect();
        let settings = self.settings().await?;
        let scope: Vec<ProviderId> = if filter.is_empty() {
            ProviderId::ALL.to_vec()
        } else {
            ProviderId::ALL
                .into_iter()
                .filter(|provider| filter.contains(provider))
                .collect()
        };
        let (generation, token) = self.search.begin(&self.cancel);
        let mut tasks: JoinSet<SearchTaskOutcome> = JoinSet::new();
        let (spawned, waiting) = spawn_provider_searches(
            self.factory.as_ref(),
            self.secrets.as_ref(),
            &settings,
            &scope,
            &query,
            &token,
            &mut tasks,
        )
        .await;
        let task_results = collect_search_tasks(&mut tasks, &token).await?;
        let (statuses, all_releases) =
            assemble_provider_results(&scope, &spawned, task_results, waiting, &token)?;
        let entries = merge_release_entries(all_releases);
        let mut stored: BTreeMap<(ProviderId, String), SearchRelease> = BTreeMap::new();
        let mut releases = Vec::with_capacity(entries.len());
        for entry in entries {
            let key = (entry.release.provider, entry.release.result_id.clone());
            stored.insert(key, entry.release.clone());
            releases.push(entry.into_result());
        }
        self.search.complete(generation, &token, stored)?;
        let partial = statuses.iter().any(|status| {
            matches!(
                status.state,
                SearchProviderState::Partial | SearchProviderState::Failed
            )
        });
        Ok(SearchResponse {
            query,
            releases,
            providers: statuses,
            partial,
        })
    }

    /// Resolves a stored search result and adds it through the normal add path.
    pub async fn download_search_result(
        &self,
        provider: ProviderId,
        result_id: &str,
    ) -> Result<TorrentSnapshot, CoreError> {
        if self.cancel.is_cancelled() {
            return Err(CoreError::Unavailable);
        }
        let Some(release) = self.search.lookup(provider, result_id) else {
            return Err(CoreError::SearchDownloadFailed {
                code: CODE_SEARCH_DOWNLOAD_FAILED,
                reason: "result_not_found",
                retry_after_secs: None,
            });
        };
        let settings = self.settings().await?;
        if !provider_enabled(&settings.search, provider) {
            return Err(CoreError::SearchDownloadFailed {
                code: CODE_SEARCH_DOWNLOAD_FAILED,
                reason: "provider_disabled",
                retry_after_secs: None,
            });
        }
        let resolved = resolve_provider(
            self.factory.as_ref(),
            provider,
            &settings.search,
            &settings.network,
            self.secrets.as_ref(),
        )
        .await;
        let client = match resolved {
            ProviderResolution::Ready(client) => client,
            ProviderResolution::NotConfigured(reason) => {
                return Err(CoreError::SearchDownloadFailed {
                    code: CODE_SEARCH_DOWNLOAD_FAILED,
                    reason,
                    retry_after_secs: None,
                });
            }
            ProviderResolution::Failed { code, reason } => {
                return Err(CoreError::SearchDownloadFailed {
                    code,
                    reason,
                    retry_after_secs: None,
                });
            }
        };
        let token = self.cancel.child_token();
        let download = match client.download(&release, &token).await {
            Ok(download) => download,
            Err(error) => {
                if token.is_cancelled() {
                    return Err(CoreError::SearchCancelled);
                }
                return Err(CoreError::SearchDownloadFailed {
                    code: error.code(),
                    reason: error.reason,
                    retry_after_secs: error.retry_after_secs,
                });
            }
        };
        if token.is_cancelled() {
            return Err(CoreError::SearchCancelled);
        }
        let source = match download {
            SearchDownload::Magnet(link) => TorrentSource::Magnet(link),
            SearchDownload::Torrent(torrent) => TorrentSource::TorrentFile(torrent.bytes.to_vec()),
        };
        self.add(AddTorrentRequest::new(source)).await
    }

    /// Stores the optional Prowlarr API key in the configured secret store.
    pub async fn set_prowlarr_api_key(&self, key: Secret<String>) -> Result<(), CoreError> {
        self.store_api_key(ProviderId::Prowlarr, &key).await
    }

    /// Deletes the stored Prowlarr API key (absent entries succeed).
    pub async fn clear_prowlarr_api_key(&self) -> Result<(), CoreError> {
        self.delete_api_key(ProviderId::Prowlarr).await
    }

    /// Stores the optional Torznab API key in the configured secret store.
    pub async fn set_torznab_api_key(&self, key: Secret<String>) -> Result<(), CoreError> {
        self.store_api_key(ProviderId::Torznab, &key).await
    }

    /// Deletes the stored Torznab API key (absent entries succeed).
    pub async fn clear_torznab_api_key(&self) -> Result<(), CoreError> {
        self.delete_api_key(ProviderId::Torznab).await
    }

    async fn store_api_key(
        &self,
        provider: ProviderId,
        key: &Secret<String>,
    ) -> Result<(), CoreError> {
        if self.cancel.is_cancelled() {
            return Err(CoreError::Unavailable);
        }
        ApiKey::new(key.expose_secret()).map_err(|error| CoreError::InvalidInput {
            field: "api_key",
            rule: error.rule,
        })?;
        validate_secret_value(key).map_err(|error| match error {
            SecretError::InvalidValue { rule } => CoreError::InvalidInput {
                field: "api_key",
                rule,
            },
            other => CoreError::Secret {
                operation: "store",
                kind: secret_error_kind(&other),
            },
        })?;
        let Some(key_name) = secret_key(provider) else {
            return Err(CoreError::Secret {
                operation: "store",
                kind: "key_invalid",
            });
        };
        let Some(store) = self.secrets.as_ref() else {
            return Err(CoreError::Secret {
                operation: "store",
                kind: "unavailable",
            });
        };
        store
            .store(&key_name, key)
            .await
            .map_err(|error| CoreError::Secret {
                operation: "store",
                kind: secret_error_kind(&error),
            })
    }

    async fn delete_api_key(&self, provider: ProviderId) -> Result<(), CoreError> {
        if self.cancel.is_cancelled() {
            return Err(CoreError::Unavailable);
        }
        let Some(key_name) = secret_key(provider) else {
            return Err(CoreError::Secret {
                operation: "delete",
                kind: "key_invalid",
            });
        };
        let Some(store) = self.secrets.as_ref() else {
            return Err(CoreError::Secret {
                operation: "delete",
                kind: "unavailable",
            });
        };
        store
            .delete(&key_name)
            .await
            .map_err(|error| CoreError::Secret {
                operation: "delete",
                kind: secret_error_kind(&error),
            })
    }

    /// Tests the persisted Prowlarr URL and stored API key.
    pub async fn test_prowlarr_connection(&self) -> Result<ConnectionInfo, CoreError> {
        self.test_connection(ProviderId::Prowlarr).await
    }

    /// Tests the persisted Torznab URL and optional stored API key.
    pub async fn test_torznab_connection(&self) -> Result<ConnectionInfo, CoreError> {
        self.test_connection(ProviderId::Torznab).await
    }

    async fn test_connection(&self, provider: ProviderId) -> Result<ConnectionInfo, CoreError> {
        if self.cancel.is_cancelled() {
            return Err(CoreError::Unavailable);
        }
        let settings = self.settings().await?;
        let url_field = match provider {
            ProviderId::TorrentsCsv => "torrents_csv_url",
            ProviderId::InternetArchive => "internet_archive_url",
            ProviderId::Prowlarr => "prowlarr_url",
            ProviderId::Torznab => "torznab_url",
        };
        let Some(url) = configured_url(&settings.search, provider) else {
            return Err(CoreError::InvalidInput {
                field: url_field,
                rule: "required",
            });
        };
        let key = match load_key(provider, self.secrets.as_ref()).await {
            KeyState::Present(key) => Some(key),
            KeyState::Missing if provider == ProviderId::Prowlarr => {
                return Err(CoreError::Secret {
                    operation: "load",
                    kind: "not_configured",
                });
            }
            KeyState::NoStore if provider == ProviderId::Prowlarr => {
                return Err(CoreError::Secret {
                    operation: "load",
                    kind: "unavailable",
                });
            }
            KeyState::Missing | KeyState::NoStore => None,
            KeyState::Unavailable(kind) => {
                return Err(CoreError::Secret {
                    operation: "load",
                    kind,
                });
            }
        };
        let network = SearchNetwork {
            proxy_url: settings.network.proxy_url.clone(),
            bind_device_name: settings.network.bind_device_name.clone(),
        };
        let token = self.cancel.child_token();
        let result = match provider {
            ProviderId::Prowlarr => {
                let Some(key) = key else {
                    return Err(CoreError::Secret {
                        operation: "load",
                        kind: "not_configured",
                    });
                };
                let client = ProwlarrProvider::new(url, key, &network).map_err(|error| {
                    CoreError::SearchProviderFailed {
                        provider: provider.as_str(),
                        code: CODE_SEARCH_UNAVAILABLE,
                        reason: error.rule,
                        retry_after_secs: None,
                    }
                })?;
                client.test_connection(&token).await
            }
            ProviderId::Torznab => {
                let client = TorznabProvider::new(url, key, &network).map_err(|error| {
                    CoreError::SearchProviderFailed {
                        provider: provider.as_str(),
                        code: CODE_SEARCH_UNAVAILABLE,
                        reason: error.rule,
                        retry_after_secs: None,
                    }
                })?;
                client.test_connection(&token).await
            }
            ProviderId::TorrentsCsv | ProviderId::InternetArchive => {
                return Err(CoreError::InvalidInput {
                    field: "provider",
                    rule: "invalid",
                });
            }
        };
        match result {
            Ok(info) => Ok(info),
            Err(_) if token.is_cancelled() => Err(CoreError::SearchCancelled),
            Err(error) => Err(CoreError::SearchProviderFailed {
                provider: provider.as_str(),
                code: error.code(),
                reason: error.reason,
                retry_after_secs: error.retry_after_secs,
            }),
        }
    }
}
