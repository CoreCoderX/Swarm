//! Fail-closed HTTP transport shared by every search provider.
//!
//! Clients never use implicit system or environment proxies (`no_proxy()` is
//! always called first), add at most one configured SOCKS5 proxy, bind the
//! configured network interface (failing closed when unavailable), filter DNS
//! answers to public addresses (except an exact configured provider origin),
//! validate every redirect hop, cap response bodies, apply per-request
//! timeouts and observe cancellation.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{CONTENT_TYPE, RETRY_AFTER};
use reqwest::redirect::Policy;
use swarm_domain::{
    MAX_HTTP_REDIRECTS, is_forbidden_hostname, is_public_ip, validate_public_http_url,
};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::error::{ProviderError, ProviderErrorKind};
use crate::model::ProviderId;
use crate::validate::same_origin;

/// Connect timeout for every provider transport.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Maximum accepted `Retry-After` value in seconds (10 minutes).
pub const MAX_RETRY_AFTER_SECS: u64 = 600;

/// Network policy snapshot used to build provider HTTP clients.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchNetwork {
    /// Optional validated SOCKS5 proxy URL (`socks5://` or `socks5h://`).
    pub proxy_url: Option<String>,
    /// Optional network interface name for binding outbound sockets.
    pub bind_device_name: Option<String>,
}

/// Which URLs a client may contact (initial requests and redirects).
#[derive(Debug, Clone)]
pub(crate) enum UrlPolicy {
    /// Only public `http`/`https` URLs without credentials.
    Public,
    /// Public URLs plus the exact configured provider origin (allowing
    /// user-run services on loopback or a LAN address).
    Configured { origin: Url },
}

impl UrlPolicy {
    pub(crate) fn configured(origin: &Url) -> Self {
        Self::Configured {
            origin: origin.clone(),
        }
    }

    pub(crate) fn allows(&self, url: &Url, allow_private_for_tests: bool) -> bool {
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.host().is_none()
        {
            return false;
        }
        match self {
            Self::Public => allow_private_for_tests || validate_public_http_url(url).is_ok(),
            // Configured providers only ever contact their own origin, even
            // for redirects. User-run Prowlarr/Torznab may live on loopback
            // or a LAN address, so same-origin is the whole policy.
            Self::Configured { origin } => same_origin(url, origin),
        }
    }
}

struct FilteringResolver {
    allow_private: bool,
    allowed_hosts: Arc<Vec<String>>,
}

impl Resolve for FilteringResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let is_allowed_host = self
            .allowed_hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(&host));
        let allow_private = self.allow_private || is_allowed_host;
        Box::pin(async move {
            if !allow_private && is_forbidden_hostname(&host) {
                return Err(io::Error::other("reserved or local hostname rejected").into());
            }
            let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|addr| allow_private || is_public_ip(addr.ip()))
                .collect();
            if resolved.is_empty() {
                return Err(io::Error::other("host resolved to no allowed address").into());
            }
            let addrs: Addrs = Box::new(resolved.into_iter());
            Ok(addrs)
        })
    }
}

fn redirect_policy(policy: UrlPolicy, allow_private_for_tests: bool) -> Policy {
    Policy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_HTTP_REDIRECTS {
            return attempt.error("too many redirects");
        }
        if policy.allows(attempt.url(), allow_private_for_tests) {
            attempt.follow()
        } else {
            attempt.error("redirect target rejected by network policy")
        }
    })
}

/// Builds a fail-closed HTTP client for one provider request profile.
pub(crate) fn build_client(
    network: &SearchNetwork,
    policy: &UrlPolicy,
    allow_private_for_tests: bool,
) -> Result<reqwest::Client, ProviderError> {
    let network_error = |_reason: &'static str| {
        ProviderError::new(ProviderErrorKind::Unavailable, "network_policy")
    };
    if let Some(proxy_url) = network.proxy_url.as_deref() {
        swarm_engine::validate_proxy_url(proxy_url).map_err(|_| network_error("proxy"))?;
    }
    if let Some(device) = network.bind_device_name.as_deref() {
        swarm_engine::validate_interface_name(device).map_err(|_| network_error("interface"))?;
    }
    let allowed_hosts: Vec<String> = match policy {
        UrlPolicy::Configured { origin } => {
            origin.host_str().map(str::to_owned).into_iter().collect()
        }
        UrlPolicy::Public => Vec::new(),
    };
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(FilteringResolver {
            allow_private: allow_private_for_tests,
            allowed_hosts: Arc::new(allowed_hosts),
        })
        .user_agent(concat!(
            "Swarm/",
            env!("CARGO_PKG_VERSION"),
            " (search provider client)"
        ))
        .redirect(redirect_policy(policy.clone(), allow_private_for_tests))
        .connect_timeout(CONNECT_TIMEOUT);
    if let Some(proxy_url) = network.proxy_url.as_deref() {
        let proxy = reqwest::Proxy::all(proxy_url).map_err(|_| network_error("proxy"))?;
        builder = builder.proxy(proxy);
    }
    #[cfg(not(windows))]
    {
        if let Some(device) = network.bind_device_name.as_deref() {
            builder = builder.interface(device);
        }
    }
    #[cfg(windows)]
    {
        if let Some(device) = network.bind_device_name.as_deref() {
            let primary_ip = swarm_engine::bind_device_primary_ip(device)
                .ok_or_else(|| network_error("interface"))?;
            builder = builder.local_address(primary_ip);
        }
    }
    builder.build().map_err(|_| network_error("client"))
}

/// Checks an initial or result URL against the client's URL policy.
pub(crate) fn ensure_url_allowed(
    policy: &UrlPolicy,
    url: &Url,
    allow_private_for_tests: bool,
) -> Result<(), ProviderError> {
    if policy.allows(url, allow_private_for_tests) {
        Ok(())
    } else {
        Err(ProviderError::new(ProviderErrorKind::Failed, "unsafe_url"))
    }
}

/// Internal transport failure classification with no third-party text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransportFailure {
    Cancelled,
    Timeout,
    Unreachable,
    RedirectRejected,
    TooLarge,
}

impl TransportFailure {
    pub(crate) fn into_provider(self) -> ProviderError {
        let reason = match self {
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
            Self::Unreachable => "unreachable",
            Self::RedirectRejected => "redirect_rejected",
            Self::TooLarge => "response_too_large",
        };
        ProviderError::new(ProviderErrorKind::Unavailable, reason)
    }

    pub(crate) fn into_download(self) -> ProviderError {
        let reason = match self {
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
            Self::Unreachable => "unreachable",
            Self::RedirectRejected => "redirect_rejected",
            Self::TooLarge => "response_too_large",
        };
        ProviderError::new(ProviderErrorKind::DownloadFailed, reason)
    }
}

/// Status, selected headers and capped body of a completed HTTP exchange.
#[derive(Debug)]
pub(crate) struct RawResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub retry_after_secs: Option<u64>,
    pub body: Bytes,
}

impl RawResponse {
    pub(crate) fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub(crate) fn media_type(&self) -> Option<String> {
        self.content_type.as_deref().map(|raw| {
            raw.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
    }

    pub(crate) fn has_torrent_content_type(&self) -> bool {
        matches!(
            self.media_type().as_deref(),
            Some("application/x-bittorrent" | "application/octet-stream")
        )
    }

    pub(crate) fn has_json_content_type(&self) -> bool {
        self.media_type()
            .as_deref()
            .is_some_and(|media| media == "application/json" || media.ends_with("+json"))
    }

    pub(crate) fn has_xml_content_type(&self) -> bool {
        self.media_type().as_deref().is_some_and(|media| {
            media == "application/xml"
                || media == "text/xml"
                || media == "application/rss+xml"
                || media == "application/atom+xml"
                || media.ends_with("+xml")
        })
    }
}

/// Executes a request with a total timeout, cancellation and a streamed body
/// cap. Body bytes are counted as they arrive instead of trusting
/// `Content-Length`.
pub(crate) async fn execute(
    request: reqwest::RequestBuilder,
    cap: usize,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<RawResponse, TransportFailure> {
    let future = async {
        let mut response = request
            .send()
            .await
            .map_err(|error| classify_reqwest(&error))?;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.chars().take(128).collect::<String>());
        let retry_after_secs = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(parse_retry_after);
        let mut body = Vec::new();
        loop {
            let chunk = response
                .chunk()
                .await
                .map_err(|error| classify_reqwest(&error))?;
            let Some(chunk) = chunk else {
                break;
            };
            if body.len().saturating_add(chunk.len()) > cap {
                return Err(TransportFailure::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(RawResponse {
            status,
            content_type,
            retry_after_secs,
            body: Bytes::from(body),
        })
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(TransportFailure::Cancelled),
        result = tokio::time::timeout(timeout, future) => match result {
            Ok(inner) => inner,
            Err(_) => Err(TransportFailure::Timeout),
        },
    }
}

fn classify_reqwest(error: &reqwest::Error) -> TransportFailure {
    if error.is_timeout() {
        TransportFailure::Timeout
    } else if error.is_redirect() {
        TransportFailure::RedirectRejected
    } else {
        TransportFailure::Unreachable
    }
}

fn parse_retry_after(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    trimmed
        .parse::<u64>()
        .ok()
        .map(|seconds| seconds.min(MAX_RETRY_AFTER_SECS))
}

/// Logs one provider operation outcome with stable, secret-free fields only.
pub(crate) fn log_outcome(provider: ProviderId, operation: &'static str, outcome: &str) {
    tracing::debug!(
        provider = provider.as_str(),
        operation,
        outcome,
        "search provider request completed"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_is_bounded_and_dates_are_ignored() {
        assert_eq!(parse_retry_after("17"), Some(17));
        assert_eq!(parse_retry_after(" 999999 "), Some(MAX_RETRY_AFTER_SECS));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"), None);
        assert_eq!(parse_retry_after("nonsense"), None);
    }

    #[test]
    fn url_policies_reject_private_targets_except_configured_origin() {
        let public = UrlPolicy::Public;
        assert!(public.allows(&Url::parse("https://archive.org/x").expect("url"), false));
        assert!(!public.allows(&Url::parse("http://127.0.0.1/x").expect("url"), false));
        assert!(!public.allows(&Url::parse("http://localhost/x").expect("url"), false));
        assert!(public.allows(&Url::parse("http://127.0.0.1/x").expect("url"), true));

        let p = UrlPolicy::configured(&Url::parse("http://127.0.0.1:9696").expect("url"));
        assert!(p.allows(
            &Url::parse("http://127.0.0.1:9696/1/download").expect("url"),
            false
        ));
        assert!(!p.allows(
            &Url::parse("http://127.0.0.1:9697/1/download").expect("url"),
            false
        ));
        assert!(!p.allows(&Url::parse("http://127.0.0.1/x").expect("url"), false));
        assert!(!p.allows(&Url::parse("https://example.com/x").expect("url"), false));
        assert!(!p.allows(&Url::parse("https://example.com/x").expect("url"), true));
    }

    #[test]
    fn client_build_fails_closed_for_invalid_network_settings() {
        let network = SearchNetwork {
            proxy_url: Some("http://proxy.example:8080".to_owned()),
            bind_device_name: None,
        };
        assert_eq!(
            build_client(&network, &UrlPolicy::Public, true)
                .expect_err("http proxy rejected")
                .reason,
            "network_policy"
        );
        let network = SearchNetwork {
            proxy_url: None,
            bind_device_name: Some("bad\ninterface".to_owned()),
        };
        assert_eq!(
            build_client(&network, &UrlPolicy::Public, true)
                .expect_err("invalid interface rejected")
                .reason,
            "network_policy"
        );
    }
}
