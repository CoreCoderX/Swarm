//! Network-address safety predicates shared by the engine and search transports.
//!
//! Search providers, torrent downloads and BEP 19 web seeds accept URLs from
//! untrusted metadata or third-party responses. Every direct connection must
//! target a public unicast address; loopback, private, link-local, CGNAT,
//! multicast, documentation and other special-purpose ranges are rejected.
//! Callers apply these predicates to literal IPs before connecting and to every
//! DNS answer and redirect hop.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use url::{Host, Url};

/// Maximum number of HTTP redirects followed by the fail-closed transports.
pub const MAX_HTTP_REDIRECTS: usize = 5;

/// Returns whether `ip` is a public unicast address safe to contact directly.
///
/// Only globally routable addresses return `true`. The predicate is
/// deliberately conservative: special-purpose ranges are rejected even when
/// they are not explicitly listed as private.
#[must_use]
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_ipv4(ip),
        IpAddr::V6(ip) => is_public_ipv6(ip),
    }
}

/// Returns whether a socket address has a public IP component.
#[must_use]
pub fn is_public_socket_addr(addr: SocketAddr) -> bool {
    is_public_ip(addr.ip())
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    if a == 0 || a == 10 || a == 127 || a >= 224 {
        return false;
    }
    if a == 100 && (64..=127).contains(&b) {
        return false; // CGNAT 100.64.0.0/10
    }
    if a == 169 && b == 254 {
        return false; // link-local
    }
    if a == 172 && (16..=31).contains(&b) {
        return false; // private
    }
    if a == 192 && b == 168 {
        return false; // private
    }
    // IETF protocol assignments, documentation, benchmarking, 6to4 relay.
    if (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || (a == 192 && b == 88 && c == 99)
    {
        return false;
    }
    if a == 192 && b == 0 && c == 0 {
        return false; // 192.0.0.0/24 special assignments
    }
    // 255.255.255.255 is already covered by a >= 224.
    true
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    // Unspecified, loopback, IPv4-compatible, NAT64 and discard-only space.
    if ip.is_unspecified() || ip.is_loopback() {
        return false;
    }
    // IPv4-mapped (::ffff:0:0/96) and IPv4-compatible (::/96) addresses.
    if segments[0] == 0 && segments[1] == 0 && segments[2] == 0 {
        if segments[3] == 0 && segments[4] == 0 && segments[5] == 0 {
            return false;
        }
        if segments[3] == 0 && segments[4] == 0 && segments[5] == 0xffff {
            return false;
        }
    }
    // Unique-local fc00::/7 and link-local fe80::/10.
    if (segments[0] & 0xfe00) == 0xfc00 || (segments[0] & 0xffc0) == 0xfe80 {
        return false;
    }
    // Deprecated site-local fec0::/10.
    if (segments[0] & 0xffc0) == 0xfec0 {
        return false;
    }
    // Multicast ff00::/8.
    if (segments[0] & 0xff00) == 0xff00 {
        return false;
    }
    // Discard-only 100::/64 (used internally by the engine for web-seed
    // piece-tracker handles and reserved by RFC 6666).
    if segments[0] == 0x0100 && segments[1] == 0 && segments[2] == 0 && segments[3] == 0 {
        return false;
    }
    // Documentation 2001:db8::/32, ORCHID 2001:10::/28, Teredo 2001::/32,
    // benchmarking 2001:2::/48, 6to4 2002::/16, documentation 3fff::/20.
    if segments[0] == 0x2001 {
        let second = segments[1];
        if second == 0x0db8 || (second & 0xfff0) == 0x0010 || second == 0x0000 || second == 0x0002 {
            return false;
        }
    }
    if segments[0] == 0x2002 {
        return false;
    }
    if (segments[0] & 0xfff0) == 0x3ff0 {
        return false;
    }
    true
}

/// Why a URL is not acceptable for a fail-closed direct HTTP request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PublicUrlError {
    /// Only `http` and `https` are allowed.
    Scheme,
    /// The URL has no host.
    MissingHost,
    /// The URL carries a username or password.
    Credentials,
    /// The host is a literal non-public IP address.
    PrivateAddress,
    /// The hostname is obviously local or reserved.
    ForbiddenHost,
}

/// Validates that `url` is an `http`/`https` URL without credentials whose
/// host is not a literal private address or an obviously-local hostname.
///
/// DNS names are not resolved here; transports must resolve them only through
/// their public-address filter.
pub fn validate_public_http_url(url: &Url) -> Result<(), PublicUrlError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(PublicUrlError::Scheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(PublicUrlError::Credentials);
    }
    let Some(host) = url.host() else {
        return Err(PublicUrlError::MissingHost);
    };
    match host {
        Host::Ipv4(ip) => {
            if !is_public_ip(IpAddr::V4(ip)) {
                return Err(PublicUrlError::PrivateAddress);
            }
        }
        Host::Ipv6(ip) => {
            if !is_public_ip(IpAddr::V6(ip)) {
                return Err(PublicUrlError::PrivateAddress);
            }
        }
        Host::Domain(domain) => {
            if is_forbidden_hostname(domain) {
                return Err(PublicUrlError::ForbiddenHost);
            }
        }
    }
    Ok(())
}

/// Returns whether a DNS name is obviously local or single-label.
///
/// This is defense in depth for redirects and literal URLs; actual DNS answers
/// are still filtered by [`is_public_ip`].
#[must_use]
#[allow(clippy::case_sensitive_file_extension_comparisons)] // hostnames, not paths; lowercased above
pub fn is_forbidden_hostname(host: &str) -> bool {
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    if normalized.is_empty() || !normalized.contains('.') {
        return true;
    }
    normalized == "localhost"
        || normalized.ends_with(".localhost")
        || normalized.ends_with(".local")
        || normalized.ends_with(".internal")
        || normalized.ends_with(".home.arpa")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("test URL parses")
    }

    #[test]
    fn classifies_ipv4_public_and_special_ranges() {
        for public in ["8.8.8.8", "1.1.1.1", "93.184.216.34", "100.128.0.1"] {
            assert!(
                is_public_ip(public.parse().expect("ipv4")),
                "{public} should be public"
            );
        }
        for private in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "169.254.1.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "239.255.255.255",
            "240.0.0.1",
            "255.255.255.255",
        ] {
            assert!(
                !is_public_ip(private.parse().expect("ipv4")),
                "{private} should be rejected"
            );
        }
    }

    #[test]
    fn classifies_ipv6_public_and_special_ranges() {
        for public in ["2606:4700:4700::1111", "2001:4860:4860::8888"] {
            assert!(
                is_public_ip(public.parse().expect("ipv6")),
                "{public} should be public"
            );
        }
        for private in [
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "100::1",
            "2001:db8::1",
            "2001::1",
            "2002::1",
            "3fff::1",
        ] {
            assert!(
                !is_public_ip(private.parse().expect("ipv6")),
                "{private} should be rejected"
            );
        }
    }

    #[test]
    fn validates_urls_and_rejects_credentials_and_local_targets() {
        assert_eq!(
            validate_public_http_url(&url("https://archive.org/download/x")),
            Ok(())
        );
        assert_eq!(
            validate_public_http_url(&url("ftp://archive.org/x")),
            Err(PublicUrlError::Scheme)
        );
        assert_eq!(
            validate_public_http_url(&url("https://user:pass@archive.org/x")),
            Err(PublicUrlError::Credentials)
        );
        assert_eq!(
            validate_public_http_url(&url("http://127.0.0.1/x")),
            Err(PublicUrlError::PrivateAddress)
        );
        assert_eq!(
            validate_public_http_url(&url("http://[::1]/x")),
            Err(PublicUrlError::PrivateAddress)
        );
        assert_eq!(
            validate_public_http_url(&url("http://localhost/x")),
            Err(PublicUrlError::ForbiddenHost)
        );
        assert_eq!(
            validate_public_http_url(&url("http://printer.local/x")),
            Err(PublicUrlError::ForbiddenHost)
        );
        assert_eq!(
            validate_public_http_url(&url("http://intranet/x")),
            Err(PublicUrlError::ForbiddenHost)
        );
        assert!(!is_public_socket_addr(
            "127.0.0.1:80".parse().expect("socket")
        ));
        assert!(is_public_socket_addr("8.8.8.8:80".parse().expect("socket")));
    }
}
