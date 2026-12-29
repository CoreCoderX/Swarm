//! Manual live check for the search providers.
//!
//! This binary is never run by automated tests and is never part of CI. It is
//! compiled only with the non-default `live-check` feature and contacts the
//! real providers configured through the environment:
//!
//! ```text
//! cargo run -p swarm-search --features live-check --bin live_search_check
//! ```
//!
//! Environment variables:
//! - `SWARM_LIVE_SEARCH_QUERY`: query text (default `public domain`).
//! - `SWARM_LIVE_SEARCH_DOWNLOAD=1`: also download and validate the first
//!   torrent-bytes result (Internet Archive web-seed `.torrent`).
//! - `SWARM_LIVE_PROXY_URL`, `SWARM_LIVE_BIND_DEVICE`: optional network
//!   policy matching the app's proxy/interface settings.
//! - `SWARM_LIVE_PROWLARR_URL` and `SWARM_LIVE_PROWLARR_API_KEY`: optional
//!   Prowlarr connection test, search and torrent download.
//! - `SWARM_LIVE_TORZNAB_URL` and optional `SWARM_LIVE_TORZNAB_API_KEY`:
//!   optional Torznab `t=caps` connection test and search.
//!
//! Output contains only provider ids, counts and stable error tokens; raw
//! provider payloads, URLs and API keys are never printed.

use std::io::Write;
use std::process::ExitCode;

use swarm_search::{
    ApiKey, InternetArchiveProvider, ProviderError, ProviderSearchRequest, ProwlarrProvider,
    SearchDownload, SearchNetwork, SearchProvider, TorrentsCsvProvider, TorznabProvider,
};
use tokio_util::sync::CancellationToken;

async fn check_provider(provider: &dyn SearchProvider, query: &str, download_first: bool) -> bool {
    let cancel = CancellationToken::new();
    let request = ProviderSearchRequest {
        query: query.to_owned(),
        limit: 5,
    };
    let mut stdout = std::io::stdout().lock();
    match provider.search(request, &cancel).await {
        Ok(result) => {
            let _ = writeln!(
                stdout,
                "{}: ok ({} releases)",
                provider.id().as_str(),
                result.releases.len()
            );
            if download_first
                && let Some(first) = result
                    .releases
                    .iter()
                    .find(|release| release.fetches_torrent_bytes())
            {
                match provider.download(first, &cancel).await {
                    Ok(SearchDownload::Torrent(torrent)) => {
                        let _ = writeln!(
                            stdout,
                            "{}: torrent download ok ({} bytes, infohash {})",
                            provider.id().as_str(),
                            torrent.bytes.len(),
                            torrent.info_hash.to_hex()
                        );
                    }
                    Ok(SearchDownload::Magnet(magnet)) => {
                        let _ = writeln!(
                            stdout,
                            "{}: download ok (magnet infohash {})",
                            provider.id().as_str(),
                            magnet.info_hash().to_hex()
                        );
                    }
                    Err(error) => {
                        let _ = writeln!(
                            stdout,
                            "{}: download failed ({} / {})",
                            provider.id().as_str(),
                            error.code(),
                            error.reason
                        );
                        return false;
                    }
                }
            }
            true
        }
        Err(error) => {
            let _ = writeln!(
                stdout,
                "{}: failed ({} / {})",
                provider.id().as_str(),
                error.code(),
                error.reason
            );
            false
        }
    }
}

fn report_connection(
    label: &str,
    result: Result<swarm_search::ConnectionInfo, ProviderError>,
) -> bool {
    let mut stdout = std::io::stdout().lock();
    match result {
        Ok(info) => {
            let _ = writeln!(
                stdout,
                "{label}: connection ok (app={}, version={})",
                info.app_name.as_deref().unwrap_or("unknown"),
                info.version.as_deref().unwrap_or("unknown")
            );
            true
        }
        Err(error) => {
            let _ = writeln!(
                stdout,
                "{label}: connection failed ({} / {})",
                error.code(),
                error.reason
            );
            false
        }
    }
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

async fn check_prowlarr(network: &SearchNetwork, query: &str, download_first: bool) -> bool {
    let (url, key) = (
        env_nonempty("SWARM_LIVE_PROWLARR_URL"),
        env_nonempty("SWARM_LIVE_PROWLARR_API_KEY"),
    );
    match (url, key) {
        (None, None) => {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout, "prowlarr: skipped (no live configuration)");
            true
        }
        (Some(url), Some(key)) => {
            let api_key = match ApiKey::new(key) {
                Ok(api_key) => api_key,
                Err(error) => {
                    let mut stdout = std::io::stdout().lock();
                    let _ = writeln!(
                        stdout,
                        "prowlarr: configuration failed ({} / {})",
                        error.field, error.rule
                    );
                    return false;
                }
            };
            let provider = match ProwlarrProvider::new(&url, api_key, network) {
                Ok(provider) => provider,
                Err(error) => {
                    let mut stdout = std::io::stdout().lock();
                    let _ = writeln!(
                        stdout,
                        "prowlarr: configuration failed ({} / {})",
                        error.field, error.rule
                    );
                    return false;
                }
            };
            let cancel = CancellationToken::new();
            let connected = report_connection("prowlarr", provider.test_connection(&cancel).await);
            let searched = check_provider(&provider, query, download_first).await;
            connected && searched
        }
        _ => {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(
                stdout,
                "prowlarr: configuration failed (set both SWARM_LIVE_PROWLARR_URL and SWARM_LIVE_PROWLARR_API_KEY)"
            );
            false
        }
    }
}

async fn check_torznab(network: &SearchNetwork, query: &str, download_first: bool) -> bool {
    let Some(url) = env_nonempty("SWARM_LIVE_TORZNAB_URL") else {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "torznab: skipped (no live configuration)");
        return true;
    };
    let key = match env_nonempty("SWARM_LIVE_TORZNAB_API_KEY") {
        Some(raw) => match ApiKey::new(raw) {
            Ok(key) => Some(key),
            Err(error) => {
                let mut stdout = std::io::stdout().lock();
                let _ = writeln!(
                    stdout,
                    "torznab: configuration failed ({} / {})",
                    error.field, error.rule
                );
                return false;
            }
        },
        None => None,
    };
    let provider = match TorznabProvider::new(&url, key, network) {
        Ok(provider) => provider,
        Err(error) => {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(
                stdout,
                "torznab: configuration failed ({} / {})",
                error.field, error.rule
            );
            return false;
        }
    };
    let cancel = CancellationToken::new();
    let connected = report_connection("torznab", provider.test_connection(&cancel).await);
    let searched = check_provider(&provider, query, download_first).await;
    connected && searched
}

#[tokio::main]
async fn main() -> ExitCode {
    let query =
        env_nonempty("SWARM_LIVE_SEARCH_QUERY").unwrap_or_else(|| "public domain".to_owned());
    let download_first =
        std::env::var("SWARM_LIVE_SEARCH_DOWNLOAD").is_ok_and(|value| value.trim() == "1");
    let network = SearchNetwork {
        proxy_url: env_nonempty("SWARM_LIVE_PROXY_URL"),
        bind_device_name: env_nonempty("SWARM_LIVE_BIND_DEVICE"),
    };

    let mut all_ok = true;
    match InternetArchiveProvider::new(&network) {
        Ok(provider) => {
            if !check_provider(&provider, &query, download_first).await {
                all_ok = false;
            }
        }
        Err(error) => {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(
                stdout,
                "internet_archive: configuration failed ({} / {})",
                error.code(),
                error.reason
            );
            all_ok = false;
        }
    }
    match TorrentsCsvProvider::new(&network) {
        Ok(provider) => {
            if !check_provider(&provider, &query, download_first).await {
                all_ok = false;
            }
        }
        Err(error) => {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(
                stdout,
                "torrents_csv: configuration failed ({} / {})",
                error.code(),
                error.reason
            );
            all_ok = false;
        }
    }
    if !check_prowlarr(&network, &query, download_first).await {
        all_ok = false;
    }
    if !check_torznab(&network, &query, download_first).await {
        all_ok = false;
    }
    if all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
