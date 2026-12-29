//! Fail-closed HTTP client construction for engine metadata fetches and
//! BEP 19 web-seed downloads.
//!
//! Both clients disable reqwest's implicit system/environment proxies before
//! adding the one configured SOCKS5 proxy, bind to the configured interface
//! (failing closed when it is unusable), resolve direct hosts through a
//! public-address-only resolver, and validate every redirect hop.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use swarm_domain::{
    MAX_HTTP_REDIRECTS, is_forbidden_hostname, is_public_ip, validate_public_http_url,
};
use url::Url;

use crate::config::EngineConfig;
use crate::error::{EngineError, EngineOperation};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const URL_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Resolves DNS names while filtering every non-public address.
///
/// The resolver is attached to reqwest clients used for direct connections and
/// local-resolution SOCKS5 (`socks5://`) proxying. With `socks5h://` the proxy
/// resolves names; literal-address and redirect checks still apply.
struct PublicOnlyResolver {
    allow_private_for_tests: bool,
}

impl PublicOnlyResolver {
    fn new(allow_private_for_tests: bool) -> Self {
        Self {
            allow_private_for_tests,
        }
    }
}

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allow_private = self.allow_private_for_tests;
        let host = name.as_str().to_owned();
        Box::pin(async move {
            if !allow_private && is_forbidden_hostname(&host) {
                return Err(io::Error::other("reserved or local hostname rejected").into());
            }
            let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|addr| allow_private || is_public_ip(addr.ip()))
                .collect();
            if resolved.is_empty() {
                return Err(io::Error::other("host did not resolve to a public address").into());
            }
            let addrs: Addrs = Box::new(resolved.into_iter());
            Ok(addrs)
        })
    }
}

fn redirect_policy(allow_private_for_tests: bool) -> Policy {
    Policy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_HTTP_REDIRECTS {
            return attempt.error("too many redirects");
        }
        let url = attempt.url();
        if validate_redirect_url(url, allow_private_for_tests) {
            attempt.follow()
        } else {
            attempt.error("redirect target rejected by network policy")
        }
    })
}

fn validate_redirect_url(url: &Url, allow_private_for_tests: bool) -> bool {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host().is_none()
    {
        return false;
    }
    allow_private_for_tests || validate_public_http_url(url).is_ok()
}

fn allow_private_for_tests(config: &EngineConfig) -> bool {
    #[cfg(any(test, feature = "testing"))]
    {
        config.allow_private_test_network
    }
    #[cfg(not(any(test, feature = "testing")))]
    {
        let _ = config;
        false
    }
}

fn base_builder(
    config: &EngineConfig,
    allow_private_for_tests: bool,
) -> Result<reqwest::ClientBuilder, EngineError> {
    let start_error = |_| EngineError::Backend {
        operation: EngineOperation::Start,
    };
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(PublicOnlyResolver::new(allow_private_for_tests));
    if let Some(proxy_url) = config.proxy_url.as_deref() {
        let proxy = reqwest::Proxy::all(proxy_url).map_err(start_error)?;
        builder = builder.proxy(proxy);
    }
    #[cfg(not(windows))]
    {
        if let Some(name) = config.bind_device_name.as_deref() {
            builder = builder.interface(name);
        }
    }
    #[cfg(windows)]
    {
        if let Some(name) = config.bind_device_name.as_deref() {
            let device = librqbit::BindDevice::new_from_name(name).map_err(|_| {
                EngineError::InvalidConfig {
                    field: "bind_device_name",
                    rule: "unavailable",
                }
            })?;
            let primary_ip = device.primary_ip().ok_or(EngineError::InvalidConfig {
                field: "bind_device_name",
                rule: "no_primary_ip",
            })?;
            builder = builder.local_address(primary_ip);
        }
    }
    Ok(builder)
}

/// Builds the HTTP client used for `.torrent` URL fetches.
pub(crate) fn build_http_client(config: &EngineConfig) -> Result<reqwest::Client, EngineError> {
    let allow_private = allow_private_for_tests(config);
    let start_error = |_| EngineError::Backend {
        operation: EngineOperation::Start,
    };
    base_builder(config, allow_private)?
        .user_agent(concat!("Swarm/", env!("CARGO_PKG_VERSION")))
        .redirect(redirect_policy(allow_private))
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(URL_REQUEST_TIMEOUT)
        .referer(false)
        .build()
        .map_err(start_error)
}

/// Builds the dedicated fail-closed client used for BEP 19 web seeds.
pub(crate) fn build_web_seed_client(config: &EngineConfig) -> Result<reqwest::Client, EngineError> {
    let allow_private = allow_private_for_tests(config);
    let start_error = |_| EngineError::Backend {
        operation: EngineOperation::Start,
    };
    base_builder(config, allow_private)?
        .user_agent(concat!("Swarm/", env!("CARGO_PKG_VERSION")))
        .redirect(redirect_policy(allow_private))
        .connect_timeout(CONNECT_TIMEOUT)
        .referer(false)
        .build()
        .map_err(start_error)
}

/// Returns whether `url` is acceptable as an initial request URL under the
/// public-address policy (with the test-only private-network override).
pub(crate) fn initial_url_allowed(url: &Url, allow_private_for_tests: bool) -> bool {
    validate_redirect_url(url, allow_private_for_tests)
}

/// Returns whether the current engine configuration permits private-address
/// test traffic (never true in production builds).
pub(crate) fn private_network_test_override(config: &EngineConfig) -> bool {
    allow_private_for_tests(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_only_resolver_filters_loopback() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let name: Name = "localhost".parse().expect("name");
            let resolver = PublicOnlyResolver::new(false);
            assert!(resolver.resolve(name).await.is_err());
        });
    }

    #[test]
    fn redirect_validation_rejects_private_and_bad_schemes() {
        assert!(validate_redirect_url(
            &Url::parse("https://archive.org/x").expect("url"),
            false
        ));
        assert!(!validate_redirect_url(
            &Url::parse("http://127.0.0.1/x").expect("url"),
            false
        ));
        assert!(!validate_redirect_url(
            &Url::parse("ftp://archive.org/x").expect("url"),
            false
        ));
        assert!(!validate_redirect_url(
            &Url::parse("https://user:pass@archive.org/x").expect("url"),
            false
        ));
        assert!(validate_redirect_url(
            &Url::parse("http://127.0.0.1:8080/x").expect("url"),
            true
        ));
    }
}
