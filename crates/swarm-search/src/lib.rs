//! Search provider clients for Swarm.
//!
//! This crate owns the [`SearchProvider`] seam, built-in keyless providers
//! (Torrents-CSV and Internet Archive), optional Prowlarr and generic Torznab
//! clients, untrusted-result validation and the fail-closed HTTP transport.
//! Orchestration, settings, secrets and active-result storage live in
//! `swarm-core`.

#![forbid(unsafe_code)]

mod bencode;
mod error;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
mod internet_archive;
mod model;
mod prowlarr;
#[cfg(test)]
mod test_support;
mod torrents_csv;
mod torznab;
pub mod transport;
mod validate;

pub use error::{
    CODE_SEARCH_DOWNLOAD_FAILED, CODE_SEARCH_INVALID_QUERY, CODE_SEARCH_PROVIDER_FAILED,
    CODE_SEARCH_RATE_LIMITED, CODE_SEARCH_UNAVAILABLE, ProviderError, ProviderErrorKind,
    SearchConfigError,
};
pub use internet_archive::{
    INTERNET_ARCHIVE_BASE_URL, InternetArchiveProvider, escape_lucene_query, is_valid_identifier,
};
pub use model::{
    ApiKey, ApiKeyPolicy, ConnectionInfo, DegradedIndexer, MAX_QUERY_CHARS, MAX_RELEASE_BYTES,
    MAX_RESULT_ID_CHARS, MAX_SOURCE_LABEL_CHARS, MAX_TITLE_CHARS, ProviderCapabilities, ProviderId,
    ProviderSearchRequest, ProviderSearchResult, SearchDownload, SearchProvider, SearchRelease,
    ValidatedTorrent,
};
pub use prowlarr::{
    Category, HealthCheck, Indexer, IndexerCapabilities, IndexerStatus, PROWLARR_API_KEY_HEADER,
    ProwlarrProvider, ProwlarrSearchQuery, SystemStatus, validate_prowlarr_url,
};
pub use torrents_csv::{TORRENTS_CSV_BASE_URL, TorrentsCsvProvider};
pub use torznab::TorznabProvider;
pub use transport::SearchNetwork;
pub use validate::{MAX_PROVIDER_URL_BYTES, validate_provider_url, validate_query};
