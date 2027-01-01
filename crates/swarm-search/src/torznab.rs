//! Optional generic Torznab provider (`t=search` RSS/XML).
//!
//! The configured base URL must be `http(s)` without userinfo, query or
//! fragment. An optional API key lives only in `SecretStore` and is attached
//! as the `apikey` query parameter only to requests whose URL stays on the
//! configured origin; it is never stored in result download URLs. Results are
//! validated RSS items: magnets or same-origin torrent URLs, validated hashes,
//! sizes, counts and categories. XML is parsed with `quick-xml` under depth,
//! item and attribute caps with DTDs rejected.

use std::time::Duration;

use async_trait::async_trait;
use quick_xml::Reader;
use quick_xml::events::{BytesEnd, BytesStart, Event};
use swarm_domain::MagnetLink;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::bencode::{TorrentValidationError, validate_torrent};
use crate::error::{ProviderError, ProviderErrorKind, SearchConfigError};
use crate::model::{
    ApiKey, ConnectionInfo, MAX_PROVIDER_RESPONSE_BYTES, MAX_RELEASE_CATEGORIES,
    MAX_SOURCE_LABEL_CHARS, MAX_TITLE_CHARS, MAX_TORRENT_BYTES, ProviderCapabilities, ProviderId,
    ProviderSearchRequest, ProviderSearchResult, ReleaseSource, SearchDownload, SearchProvider,
    SearchRelease,
};
use crate::transport::{
    RawResponse, SearchNetwork, TransportFailure, UrlPolicy, build_client, ensure_url_allowed,
    execute, log_outcome,
};
use crate::validate::{
    parse_optional_info_hash, parse_optional_size_u64, parse_rfc2822_unix, parse_rfc3339_unix,
    same_origin, sanitize_text, validate_provider_url, validate_query,
};

const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_QUERY_LIMIT: u32 = 100;
const MAX_XML_DEPTH: usize = 16;
const MAX_ITEMS: usize = 500;
const MAX_ITEM_ATTRS: usize = 64;
const MAX_XML_FIELD_BYTES: usize = 16_384;
const MAX_XML_ATTRIBUTES: usize = 32;
const MAX_RESULT_URL_BYTES: usize = 8_192;
const TORZNAB_NS_PREFIX: &str = "torznab";
const TORRENT_MEDIA_TYPE: &str = "application/x-bittorrent";

/// Optional generic Torznab provider.
pub struct TorznabProvider {
    base: Url,
    key: Option<ApiKey>,
    client: reqwest::Client,
    policy: UrlPolicy,
    allow_private_for_tests: bool,
}

impl std::fmt::Debug for TorznabProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TorznabProvider")
            .field("base_origin", &self.base.origin().ascii_serialization())
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .finish_non_exhaustive()
    }
}

impl TorznabProvider {
    /// Creates a Torznab provider from a validated base URL and optional key.
    ///
    /// Embedded credentials are rejected by `validate_provider_url` and API
    /// keys always come from the caller's `SecretStore` lookup.
    pub fn new(
        base_url: &str,
        key: Option<ApiKey>,
        network: &SearchNetwork,
    ) -> Result<Self, SearchConfigError> {
        let base = validate_provider_url("torznab_url", base_url)?;
        Self::build(base, key, network, false).map_err(|_| SearchConfigError {
            field: "torznab_url",
            rule: "network_policy",
        })
    }

    /// Creates a loopback-test provider against a local stub. Available only
    /// with the non-default `testing` feature or in unit tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn for_test_base(
        base_url: &str,
        key: Option<ApiKey>,
        network: &SearchNetwork,
    ) -> Result<Self, SearchConfigError> {
        let base = validate_provider_url("torznab_url", base_url)?;
        Self::build(base, key, network, true).map_err(|_| SearchConfigError {
            field: "torznab_url",
            rule: "network_policy",
        })
    }

    fn build(
        base: Url,
        key: Option<ApiKey>,
        network: &SearchNetwork,
        allow_private_for_tests: bool,
    ) -> Result<Self, ProviderError> {
        let policy = UrlPolicy::configured(&base);
        let client = build_client(network, &policy, allow_private_for_tests)?;
        Ok(Self {
            base,
            key,
            client,
            policy,
            allow_private_for_tests,
        })
    }

    /// Builds a request URL on the configured origin, adding `apikey` only
    /// when a key is configured.
    fn request_url(&self, params: &[(&str, &str)]) -> Result<Url, ProviderError> {
        let mut url = self.base.clone();
        url.set_query(None);
        url.set_fragment(None);
        {
            let mut pairs = url.query_pairs_mut();
            for (name, value) in params {
                pairs.append_pair(name, value);
            }
            if let Some(key) = &self.key {
                pairs.append_pair("apikey", key.expose());
            }
        }
        ensure_url_allowed(&self.policy, &url, self.allow_private_for_tests)?;
        Ok(url)
    }

    /// Builds a same-origin enclosure download URL, appending the configured
    /// API key only after the origin check succeeds.
    fn download_url(&self, stored: &Url) -> Result<Url, ProviderError> {
        if !url_is_same_origin_http(stored, &self.base) || has_embedded_secret_param(stored) {
            return Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "unsafe_url",
            ));
        }
        let mut url = stored.clone();
        url.set_fragment(None);
        if let Some(key) = &self.key {
            url.query_pairs_mut().append_pair("apikey", key.expose());
        }
        ensure_url_allowed(&self.policy, &url, self.allow_private_for_tests)
            .map_err(|_| ProviderError::new(ProviderErrorKind::DownloadFailed, "unsafe_url"))?;
        Ok(url)
    }

    async fn fetch_xml(
        &self,
        operation: &'static str,
        url: Url,
        cancel: &CancellationToken,
    ) -> Result<RawResponse, ProviderError> {
        let response = execute(
            self.client.get(url),
            MAX_PROVIDER_RESPONSE_BYTES,
            SEARCH_TIMEOUT,
            cancel,
        )
        .await
        .map_err(map_search_transport)?;
        match response.status {
            200..=299 => {
                if response.has_xml_content_type() {
                    Ok(response)
                } else {
                    Err(ProviderError::new(
                        ProviderErrorKind::Failed,
                        "invalid_content_type",
                    ))
                }
            }
            400 | 422 => Err(ProviderError::new(
                ProviderErrorKind::Failed,
                "invalid_request",
            )),
            401 | 403 => Err(ProviderError::new(
                ProviderErrorKind::Failed,
                "unauthorized",
            )),
            404 => Err(ProviderError::new(ProviderErrorKind::Failed, "not_found")),
            429 => Err(ProviderError::rate_limited(
                "rate_limited",
                response.retry_after_secs,
            )),
            500..=599 => Err(ProviderError::new(
                ProviderErrorKind::Unavailable,
                "server_error",
            )),
            _ => {
                let _ = operation;
                Err(ProviderError::new(ProviderErrorKind::Failed, "http_status"))
            }
        }
    }

    /// Tests the endpoint by requesting `t=caps` and parsing the XML caps
    /// document. This is the only Torznab operation used for connection tests.
    pub async fn test_connection(
        &self,
        cancel: &CancellationToken,
    ) -> Result<ConnectionInfo, ProviderError> {
        let url = self.request_url(&[("t", "caps")])?;
        let response = self.fetch_xml("caps", url, cancel).await?;
        let parsed = parse_xml_document(response_xml(&response)?)?;
        match parsed {
            ParsedXml::Caps {
                server_title,
                server_version,
            } => {
                log_outcome(ProviderId::Torznab, "caps", "ok");
                Ok(ConnectionInfo {
                    app_name: server_title
                        .as_deref()
                        .and_then(|name| sanitize_text(name, MAX_SOURCE_LABEL_CHARS)),
                    version: server_version
                        .as_deref()
                        .and_then(|version| sanitize_text(version, 64)),
                    instance_name: None,
                })
            }
            ParsedXml::Error { code } => Err(error_code_error(code.as_deref())),
            ParsedXml::Rss { .. } => Err(ProviderError::new(
                ProviderErrorKind::Failed,
                "invalid_response",
            )),
        }
    }

    async fn run_search(
        &self,
        request: ProviderSearchRequest,
        cancel: &CancellationToken,
    ) -> Result<ProviderSearchResult, ProviderError> {
        let query = validate_query(&request.query)?;
        let limit = request.limit.clamp(1, MAX_QUERY_LIMIT);
        let limit_text = limit.to_string();
        let url = self.request_url(&[
            ("t", "search"),
            ("q", query.as_str()),
            ("limit", limit_text.as_str()),
            ("offset", "0"),
        ])?;
        let response = self.fetch_xml("search", url, cancel).await?;
        let releases = parse_search_body(&self.base, &response.body, limit)?;
        log_outcome(ProviderId::Torznab, "search", "ok");
        Ok(ProviderSearchResult {
            releases,
            degraded: Vec::new(),
        })
    }
}

/// Parses a Torznab `t=search` XML response body into validated releases.
pub(crate) fn parse_search_body(
    base: &Url,
    body: &[u8],
    limit: u32,
) -> Result<Vec<SearchRelease>, ProviderError> {
    let xml = std::str::from_utf8(body)
        .map_err(|_| ProviderError::new(ProviderErrorKind::Failed, "invalid_response"))?;
    let parsed = parse_xml_document(xml)?;
    let items = match parsed {
        ParsedXml::Rss { items } => items,
        ParsedXml::Error { code } => return Err(error_code_error(code.as_deref())),
        ParsedXml::Caps { .. } => {
            return Err(ProviderError::new(
                ProviderErrorKind::Failed,
                "invalid_response",
            ));
        }
    };
    let limit = limit.clamp(1, MAX_QUERY_LIMIT);
    let mut releases = Vec::new();
    for (index, raw_item) in items.into_iter().enumerate() {
        if releases.len() >= usize::try_from(limit).unwrap_or(usize::MAX) {
            break;
        }
        if let Some(release) = validate_item(base, &raw_item, index) {
            releases.push(release);
        }
    }
    Ok(releases)
}

fn validate_item(base: &Url, raw: &RawItem, index: usize) -> Option<SearchRelease> {
    let title = raw
        .title
        .as_deref()
        .and_then(|title| sanitize_text(title, MAX_TITLE_CHARS))?;
    let mut info_hash_raw: Option<&str> = None;
    let mut magnet_raw: Option<&str> = None;
    let mut size_attr: Option<&str> = None;
    let mut seeders: Option<u32> = None;
    let mut leechers: Option<u32> = None;
    let mut category_ids: Vec<i32> = Vec::new();
    for (name, value) in &raw.attrs {
        let value = value.trim();
        match name.as_str() {
            "infohash" => info_hash_raw = Some(value),
            "magneturl" => magnet_raw = Some(value),
            "seeders" => seeders = parse_count(value),
            "leechers" => leechers = parse_count(value),
            "size" => size_attr = Some(value),
            "category" => {
                if let Ok(category) = value.parse::<i32>()
                    && category > 0
                    && !category_ids.contains(&category)
                    && category_ids.len() < MAX_RELEASE_CATEGORIES
                {
                    category_ids.push(category);
                }
            }
            _ => {}
        }
    }
    let Ok(info_hash) = parse_optional_info_hash(info_hash_raw) else {
        return None;
    };
    let size_bytes = if let Some(raw_size) = size_attr {
        let size = raw_size.parse::<u64>().ok()?;
        parse_optional_size_u64(Some(size)).ok()?
    } else {
        match raw
            .enclosure_length
            .as_deref()
            .map(str::trim)
            .and_then(|length| length.parse::<u64>().ok())
        {
            Some(length) => parse_optional_size_u64(Some(length)).ok()?,
            None => None,
        }
    };
    let published_unix_secs = raw
        .pub_date
        .as_deref()
        .map(str::trim)
        .and_then(|value| parse_rfc2822_unix(value).or_else(|| parse_rfc3339_unix(value)));

    let magnet = magnet_raw
        .filter(|raw_magnet| !raw_magnet.is_empty())
        .and_then(parse_magnet);
    let source = if let Some(link) = magnet {
        if let Some(expected) = info_hash
            && expected != link.info_hash()
        {
            return None;
        }
        ReleaseSource::Magnet(link)
    } else {
        let candidate = raw
            .enclosure_url
            .as_deref()
            .or(raw.link.as_deref())
            .map(str::trim)?;
        let url = parse_same_origin_url(candidate, base)?;
        ReleaseSource::TorrentUrl(url)
    };
    let info_hash = match &source {
        ReleaseSource::Magnet(link) => Some(link.info_hash()),
        _ => info_hash,
    };
    Some(SearchRelease {
        provider: ProviderId::Torznab,
        result_id: format!("torznab-{index}"),
        title,
        info_hash,
        size_bytes,
        seeders,
        leechers,
        category_ids,
        source_label: Some("Torznab".to_owned()),
        published_unix_secs,
        source,
    })
}

#[async_trait]
impl SearchProvider for TorznabProvider {
    fn id(&self) -> ProviderId {
        ProviderId::Torznab
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::of(ProviderId::Torznab)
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
        match &release.source {
            ReleaseSource::Magnet(link) => Ok(SearchDownload::Magnet(link.clone())),
            ReleaseSource::TorrentUrl(stored) => {
                let url = self.download_url(stored)?;
                let mut headers = reqwest::header::HeaderMap::new();
                headers.insert(
                    reqwest::header::ACCEPT,
                    reqwest::header::HeaderValue::from_static(TORRENT_MEDIA_TYPE),
                );
                let response = execute(
                    self.client.get(url).headers(headers),
                    MAX_TORRENT_BYTES.saturating_add(1),
                    DOWNLOAD_TIMEOUT,
                    cancel,
                )
                .await
                .map_err(map_download_transport)?;
                match response.status {
                    200..=299 => {}
                    401 | 403 => {
                        return Err(ProviderError::new(
                            ProviderErrorKind::DownloadFailed,
                            "unauthorized",
                        ));
                    }
                    404 | 410 => {
                        return Err(ProviderError::new(
                            ProviderErrorKind::DownloadFailed,
                            "not_found",
                        ));
                    }
                    429 => {
                        return Err(ProviderError::rate_limited(
                            "rate_limited",
                            response.retry_after_secs,
                        ));
                    }
                    _ => {
                        return Err(ProviderError::new(
                            ProviderErrorKind::DownloadFailed,
                            "http_status",
                        ));
                    }
                }
                if !response.has_torrent_content_type() {
                    return Err(ProviderError::new(
                        ProviderErrorKind::DownloadFailed,
                        "invalid_content_type",
                    ));
                }
                let validated = validate_torrent(response.body, release.info_hash).map_err(
                    |error| match error {
                        TorrentValidationError::InfoHashMismatch => ProviderError::new(
                            ProviderErrorKind::DownloadFailed,
                            "info_hash_mismatch",
                        ),
                        TorrentValidationError::Malformed
                        | TorrentValidationError::MissingInfo
                        | TorrentValidationError::InvalidInfo => {
                            ProviderError::new(ProviderErrorKind::DownloadFailed, "invalid_torrent")
                        }
                    },
                )?;
                log_outcome(ProviderId::Torznab, "download", "ok");
                Ok(SearchDownload::Torrent(validated))
            }
            ReleaseSource::ProwlarrProxy(_) => Err(ProviderError::new(
                ProviderErrorKind::DownloadFailed,
                "invalid_source",
            )),
        }
    }
}

fn response_xml(response: &RawResponse) -> Result<&str, ProviderError> {
    std::str::from_utf8(&response.body)
        .map_err(|_| ProviderError::new(ProviderErrorKind::Failed, "invalid_response"))
}

fn map_search_transport(failure: TransportFailure) -> ProviderError {
    match failure {
        TransportFailure::Cancelled => {
            ProviderError::new(ProviderErrorKind::Unavailable, "cancelled")
        }
        TransportFailure::Timeout => ProviderError::new(ProviderErrorKind::Unavailable, "timeout"),
        TransportFailure::Unreachable => {
            ProviderError::new(ProviderErrorKind::Unavailable, "unreachable")
        }
        TransportFailure::RedirectRejected => {
            ProviderError::new(ProviderErrorKind::Failed, "redirect_rejected")
        }
        TransportFailure::TooLarge => {
            ProviderError::new(ProviderErrorKind::Failed, "response_too_large")
        }
    }
}

fn map_download_transport(failure: TransportFailure) -> ProviderError {
    match failure {
        TransportFailure::Cancelled => {
            ProviderError::new(ProviderErrorKind::DownloadFailed, "cancelled")
        }
        TransportFailure::Timeout => {
            ProviderError::new(ProviderErrorKind::DownloadFailed, "timeout")
        }
        TransportFailure::Unreachable => {
            ProviderError::new(ProviderErrorKind::DownloadFailed, "unreachable")
        }
        TransportFailure::RedirectRejected => {
            ProviderError::new(ProviderErrorKind::DownloadFailed, "redirect_rejected")
        }
        TransportFailure::TooLarge => {
            ProviderError::new(ProviderErrorKind::DownloadFailed, "response_too_large")
        }
    }
}

fn error_code_error(code: Option<&str>) -> ProviderError {
    let numeric = code.and_then(|raw| raw.trim().parse::<u32>().ok());
    match numeric {
        Some(100..=102) => ProviderError::new(ProviderErrorKind::Failed, "unauthorized"),
        Some(200 | 201) => ProviderError::new(ProviderErrorKind::Failed, "invalid_request"),
        Some(500..=503) => ProviderError::rate_limited("rate_limited", None),
        _ => ProviderError::new(ProviderErrorKind::Failed, "provider_error"),
    }
}

fn parse_count(value: &str) -> Option<u32> {
    let parsed = value.parse::<i64>().ok()?;
    if parsed < 0 {
        None
    } else {
        Some(u32::try_from(parsed).unwrap_or(u32::MAX))
    }
}

fn parse_magnet(raw: &str) -> Option<MagnetLink> {
    if raw.is_empty()
        || raw.len() > MAX_RESULT_URL_BYTES
        || raw.chars().any(char::is_control)
        || raw.trim() != raw
    {
        return None;
    }
    let is_magnet = raw
        .as_bytes()
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"magnet:"));
    if !is_magnet {
        return None;
    }
    MagnetLink::parse(raw).ok()
}

fn parse_same_origin_url(raw: &str, base: &Url) -> Option<Url> {
    if raw.is_empty()
        || raw.len() > MAX_RESULT_URL_BYTES
        || raw.chars().any(char::is_control)
        || raw.trim() != raw
    {
        return None;
    }
    let mut url = Url::parse(raw).ok()?;
    if !url_is_same_origin_http(&url, base) {
        return None;
    }
    if has_embedded_secret_param(&url) {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

fn has_embedded_secret_param(url: &Url) -> bool {
    url.query_pairs().any(|(key, _)| {
        ["apikey", "passkey", "password"]
            .iter()
            .any(|secret| key.eq_ignore_ascii_case(secret))
    })
}

fn url_is_same_origin_http(url: &Url, base: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && same_origin(url, base)
}

// ---------------------------------------------------------------------------
// XML parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum RootKind {
    Rss,
    Caps,
    Error,
}

#[derive(Debug, Clone, Copy)]
enum Field {
    Title,
    Link,
    PubDate,
}

#[derive(Debug, Default)]
pub(crate) struct RawItem {
    title: Option<String>,
    link: Option<String>,
    pub_date: Option<String>,
    enclosure_url: Option<String>,
    enclosure_length: Option<String>,
    attrs: Vec<(String, String)>,
}

enum ParsedXml {
    Rss {
        items: Vec<RawItem>,
    },
    Caps {
        server_title: Option<String>,
        server_version: Option<String>,
    },
    Error {
        code: Option<String>,
    },
}

fn tag_identity(element: &BytesStart<'_>) -> Result<(String, Option<String>), ()> {
    let local = std::str::from_utf8(element.local_name().as_ref())
        .map_err(|_| ())?
        .to_ascii_lowercase();
    let prefix = element.name().prefix().and_then(|prefix| {
        std::str::from_utf8(prefix.as_ref())
            .ok()
            .map(str::to_ascii_lowercase)
    });
    Ok((local, prefix))
}

fn end_identity(element: &BytesEnd<'_>) -> Result<String, ()> {
    let local = std::str::from_utf8(element.local_name().as_ref())
        .map_err(|_| ())?
        .to_ascii_lowercase();
    Ok(local)
}

fn collect_attributes(element: &BytesStart<'_>) -> Result<Vec<(String, String)>, ()> {
    let mut attrs = Vec::new();
    for attribute in element.attributes().with_checks(true) {
        if attrs.len() >= MAX_XML_ATTRIBUTES {
            return Err(());
        }
        let attribute = attribute.map_err(|_| ())?;
        let key = std::str::from_utf8(attribute.key.local_name().as_ref())
            .map_err(|_| ())?
            .to_ascii_lowercase();
        let value = attribute
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|_| ())?;
        if value.len() > MAX_XML_FIELD_BYTES {
            return Err(());
        }
        if attrs.iter().any(|(existing, _)| *existing == key) {
            return Err(());
        }
        attrs.push((key, value.into_owned()));
    }
    Ok(attrs)
}

fn attribute_value<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn push_capped(buffer: &mut String, text: &str) {
    if buffer.len() >= MAX_XML_FIELD_BYTES {
        return;
    }
    let mut used = 0usize;
    for ch in text.chars() {
        let len = ch.len_utf8();
        if buffer.len().saturating_add(used).saturating_add(len) > MAX_XML_FIELD_BYTES {
            break;
        }
        used = used.saturating_add(len);
    }
    if let Some(prefix) = text.get(..used) {
        buffer.push_str(prefix);
    }
}

fn field_slot(item: &mut RawItem, field: Field) -> &mut Option<String> {
    match field {
        Field::Title => &mut item.title,
        Field::Link => &mut item.link,
        Field::PubDate => &mut item.pub_date,
    }
}

fn apply_enclosure(item: &mut RawItem, attrs: &[(String, String)]) {
    let media_type = attribute_value(attrs, "type").map(str::to_ascii_lowercase);
    if let Some(media_type) = media_type.as_deref()
        && media_type != TORRENT_MEDIA_TYPE
        && media_type != "application/octet-stream"
    {
        return;
    }
    let Some(url) = attribute_value(attrs, "url") else {
        return;
    };
    if url.is_empty() || url.len() > MAX_XML_FIELD_BYTES {
        return;
    }
    if item.enclosure_url.is_none() {
        item.enclosure_url = Some(url.to_owned());
        item.enclosure_length = attribute_value(attrs, "length").map(str::to_owned);
    }
}

fn apply_torznab_attribute(item: &mut RawItem, attrs: &[(String, String)]) {
    let Some(name) = attribute_value(attrs, "name") else {
        return;
    };
    let Some(value) = attribute_value(attrs, "value") else {
        return;
    };
    if name.is_empty() || name.len() > 64 || value.len() > MAX_XML_FIELD_BYTES {
        return;
    }
    if item.attrs.len() >= MAX_ITEM_ATTRS {
        return;
    }
    item.attrs
        .push((name.to_ascii_lowercase(), value.to_owned()));
}

fn resolve_reference(reference: &quick_xml::events::BytesRef<'_>) -> Result<String, ()> {
    let decoded = reference.decode().map_err(|_| ())?;
    let name = decoded.as_ref();
    match name {
        "amp" => return Ok("&".to_owned()),
        "lt" => return Ok("<".to_owned()),
        "gt" => return Ok(">".to_owned()),
        "quot" => return Ok("\"".to_owned()),
        "apos" => return Ok("'".to_owned()),
        _ => {}
    }
    let Some(rest) = name.strip_prefix('#') else {
        return Err(());
    };
    let code = if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
        u32::from_str_radix(hex, 16).map_err(|_| ())?
    } else {
        rest.parse::<u32>().map_err(|_| ())?
    };
    let resolved = char::from_u32(code).ok_or(())?;
    Ok(resolved.to_string())
}

fn parse_xml_document(xml: &str) -> Result<ParsedXml, ProviderError> {
    parse_xml_inner(xml)
        .map_err(|()| ProviderError::new(ProviderErrorKind::Failed, "invalid_response"))
}

// Single-pass XML state machine; splitting it would scatter the depth and
// field-state invariants across helpers.
#[allow(clippy::too_many_lines)]
fn parse_xml_inner(xml: &str) -> Result<ParsedXml, ()> {
    let mut reader = Reader::from_str(xml);
    let mut depth = 0usize;
    let mut root: Option<RootKind> = None;
    let mut root_closed = false;
    let mut items: Vec<RawItem> = Vec::new();
    let mut item: Option<RawItem> = None;
    let mut field: Option<Field> = None;
    let mut error_code: Option<String> = None;
    let mut caps_title: Option<String> = None;
    let mut caps_version: Option<String> = None;

    loop {
        match reader.read_event().map_err(|_| ())? {
            Event::Start(element) => {
                if depth == 0 && root.is_some() && root_closed {
                    return Err(());
                }
                depth = depth.saturating_add(1);
                if depth > MAX_XML_DEPTH {
                    return Err(());
                }
                let (local, prefix) = tag_identity(&element)?;
                if depth == 1 {
                    match local.as_str() {
                        "rss" => root = Some(RootKind::Rss),
                        "caps" => root = Some(RootKind::Caps),
                        "error" => {
                            root = Some(RootKind::Error);
                            let attrs = collect_attributes(&element)?;
                            error_code = attribute_value(&attrs, "code").map(str::to_owned);
                        }
                        _ => return Err(()),
                    }
                    continue;
                }
                match root {
                    Some(RootKind::Rss) => {
                        if depth == 3 && local == "item" {
                            if item.is_some() || items.len() >= MAX_ITEMS {
                                return Err(());
                            }
                            item = Some(RawItem::default());
                        } else if depth == 4
                            && let Some(current) = item.as_mut()
                        {
                            match local.as_str() {
                                "title" | "link" | "pubdate" => {
                                    let slot = match local.as_str() {
                                        "title" => Field::Title,
                                        "link" => Field::Link,
                                        _ => Field::PubDate,
                                    };
                                    *field_slot(current, slot) = None;
                                    field = Some(slot);
                                }
                                "enclosure" => {
                                    let attrs = collect_attributes(&element)?;
                                    apply_enclosure(current, &attrs);
                                }
                                "attr" if prefix.as_deref() == Some(TORZNAB_NS_PREFIX) => {
                                    let attrs = collect_attributes(&element)?;
                                    apply_torznab_attribute(current, &attrs);
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(RootKind::Caps) => {
                        if depth == 2 && local == "server" {
                            let attrs = collect_attributes(&element)?;
                            caps_title = attribute_value(&attrs, "title").map(str::to_owned);
                            caps_version = attribute_value(&attrs, "version").map(str::to_owned);
                        }
                    }
                    Some(RootKind::Error) | None => {}
                }
            }
            Event::Empty(element) => {
                let effective_depth = depth.saturating_add(1);
                if effective_depth > MAX_XML_DEPTH {
                    return Err(());
                }
                let (local, prefix) = tag_identity(&element)?;
                if effective_depth == 1 {
                    if root.is_some() {
                        return Err(());
                    }
                    match local.as_str() {
                        "rss" => {
                            root = Some(RootKind::Rss);
                            root_closed = true;
                        }
                        "caps" => {
                            root = Some(RootKind::Caps);
                            root_closed = true;
                        }
                        "error" => {
                            root = Some(RootKind::Error);
                            root_closed = true;
                            let attrs = collect_attributes(&element)?;
                            error_code = attribute_value(&attrs, "code").map(str::to_owned);
                        }
                        _ => return Err(()),
                    }
                    continue;
                }
                match root {
                    Some(RootKind::Rss) => {
                        if effective_depth == 4
                            && let Some(current) = item.as_mut()
                        {
                            match local.as_str() {
                                "enclosure" => {
                                    let attrs = collect_attributes(&element)?;
                                    apply_enclosure(current, &attrs);
                                }
                                "attr" if prefix.as_deref() == Some(TORZNAB_NS_PREFIX) => {
                                    let attrs = collect_attributes(&element)?;
                                    apply_torznab_attribute(current, &attrs);
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(RootKind::Caps) => {
                        if effective_depth == 2 && local == "server" {
                            let attrs = collect_attributes(&element)?;
                            caps_title = attribute_value(&attrs, "title").map(str::to_owned);
                            caps_version = attribute_value(&attrs, "version").map(str::to_owned);
                        }
                    }
                    Some(RootKind::Error) | None => {}
                }
            }
            Event::Text(text) => {
                let decoded = text.decode().map_err(|_| ())?;
                if depth == 0 {
                    if !decoded.trim().is_empty() {
                        return Err(());
                    }
                } else if let (Some(current), Some(active)) = (item.as_mut(), field) {
                    let buffer = field_slot(current, active).get_or_insert_with(String::new);
                    push_capped(buffer, decoded.as_ref());
                }
            }
            Event::CData(data) => {
                let bytes: &[u8] = &data;
                let decoded = std::str::from_utf8(bytes).map_err(|_| ())?;
                if depth == 0 && !decoded.trim().is_empty() {
                    return Err(());
                }
                if let (Some(current), Some(active)) = (item.as_mut(), field) {
                    let buffer = field_slot(current, active).get_or_insert_with(String::new);
                    push_capped(buffer, decoded);
                }
            }
            Event::GeneralRef(reference) => {
                let resolved = resolve_reference(&reference)?;
                if depth == 0 {
                    if !resolved.trim().is_empty() {
                        return Err(());
                    }
                } else if let (Some(current), Some(active)) = (item.as_mut(), field) {
                    let buffer = field_slot(current, active).get_or_insert_with(String::new);
                    push_capped(buffer, &resolved);
                }
            }
            Event::End(end) => {
                if depth == 0 {
                    return Err(());
                }
                let local = end_identity(&end)?;
                if depth == 4 {
                    field = None;
                } else if depth == 3 && local == "item" {
                    if let Some(current) = item.take() {
                        items.push(current);
                    }
                    field = None;
                } else if depth == 1 {
                    root_closed = true;
                }
                depth = depth.saturating_sub(1);
            }
            Event::DocType(_) => return Err(()),
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
            Event::Eof => break,
        }
    }
    if depth != 0 {
        return Err(());
    }
    match root.ok_or(())? {
        RootKind::Rss => Ok(ParsedXml::Rss { items }),
        RootKind::Caps => Ok(ParsedXml::Caps {
            server_title: caps_title,
            server_version: caps_version,
        }),
        RootKind::Error => Ok(ParsedXml::Error { code: error_code }),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::test_support::{StubRequest, StubResponse, StubServer, fixture, test_client};
    use swarm_domain::InfoHash;

    const TEST_KEY: &str = "torznab-test-key-sentinel-7731";
    const FIXTURE_HASH: &str = "e518da0db3c42d45b23fcac724077c37b2b1278b";
    const FIXTURE_BASE: &str = "http://127.0.0.1:47900";
    const CAPS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<caps>
  <server title="Swarm Legal Torznab Stub" version="1.0" />
  <limits max="100" default="100" />
  <searching><search available="yes" supportedParams="q" /></searching>
  <categories><category id="2000" name="Movies" /></categories>
</caps>"#;

    fn key() -> ApiKey {
        ApiKey::new(TEST_KEY).expect("test key")
    }

    fn provider_for(server: &StubServer, with_key: bool) -> TorznabProvider {
        let base = server.url();
        let policy = UrlPolicy::configured(&base);
        TorznabProvider {
            base,
            key: with_key.then(key),
            client: test_client(&policy).expect("test client"),
            policy,
            allow_private_for_tests: true,
        }
    }

    fn provider_for_base(base: Url, with_key: bool) -> TorznabProvider {
        let policy = UrlPolicy::configured(&base);
        TorznabProvider {
            base,
            key: with_key.then(key),
            client: test_client(&policy).expect("test client"),
            policy,
            allow_private_for_tests: true,
        }
    }

    fn search_request(query: &str, limit: u32) -> ProviderSearchRequest {
        ProviderSearchRequest {
            query: query.to_owned(),
            limit,
        }
    }

    fn query_value<'a>(request: &'a StubRequest, name: &str) -> Option<&'a str> {
        request
            .query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn release_with_source(provider: &TorznabProvider, source: ReleaseSource) -> SearchRelease {
        let stored = if matches!(source, ReleaseSource::Magnet(_)) {
            source
        } else {
            ReleaseSource::TorrentUrl(same_origin_test_url(provider, "/torrents/item.torrent"))
        };
        SearchRelease {
            provider: ProviderId::Torznab,
            result_id: "torznab-0".to_owned(),
            title: "Test".to_owned(),
            info_hash: Some(FIXTURE_HASH.parse::<InfoHash>().expect("hash")),
            size_bytes: Some(10),
            seeders: None,
            leechers: None,
            category_ids: Vec::new(),
            source_label: None,
            published_unix_secs: None,
            source: stored,
        }
    }

    fn same_origin_test_url(provider: &TorznabProvider, path: &str) -> Url {
        let mut url = provider.base.clone();
        url.set_path(path);
        url.set_query(None);
        url.set_fragment(None);
        url
    }

    #[tokio::test]
    async fn caps_connection_test_sends_key_only_when_configured() {
        let server = StubServer::start(|_| StubResponse::xml(200, CAPS_XML)).await;
        let provider = provider_for(&server, true);
        let info = provider
            .test_connection(&CancellationToken::new())
            .await
            .expect("caps");
        assert_eq!(info.app_name.as_deref(), Some("Swarm Legal Torznab Stub"));
        assert_eq!(info.version.as_deref(), Some("1.0"));
        assert_eq!(info.instance_name, None);
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let request = requests.first().expect("request");
        assert_eq!(request.path, "/");
        assert_eq!(query_value(request, "t"), Some("caps"));
        assert_eq!(query_value(request, "apikey"), Some(TEST_KEY));
        assert!(!request.headers.contains_key("x-api-key"));
        let debug = format!("{provider:?}");
        assert!(!debug.contains(TEST_KEY));
        assert!(debug.contains("redacted"));
        server.stop().await;

        let server = StubServer::start(|_| StubResponse::xml(200, CAPS_XML)).await;
        let provider = provider_for(&server, false);
        provider
            .test_connection(&CancellationToken::new())
            .await
            .expect("caps without key");
        let requests = server.requests();
        assert_eq!(
            query_value(requests.first().expect("request"), "apikey"),
            None
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn search_parses_fixture_and_downloads_same_origin_enclosure() {
        let base = Arc::new(Mutex::new(String::new()));
        let holder = Arc::clone(&base);
        let fixture_xml = fixture("search/torznab_search.xml");
        let torrent_bytes: &'static [u8] =
            include_bytes!("../../../fixtures/prowlarr/download.torrent");
        let server = StubServer::start(move |request| {
            let base = holder.lock().expect("base").clone();
            match request.path.as_str() {
                "/" => StubResponse::xml(200, fixture_xml.replace(FIXTURE_BASE, &base)),
                "/torrents/swarm-legal-test-2.torrent" => {
                    StubResponse::text(200, "application/x-bittorrent", torrent_bytes)
                }
                _ => StubResponse::text(404, "text/plain", "not found"),
            }
        })
        .await;
        *base.lock().expect("base") = server.base_url();
        let provider = provider_for(&server, true);
        let cancel = CancellationToken::new();
        let result = provider
            .search(search_request("legal", 50), &cancel)
            .await
            .expect("search");
        assert_eq!(result.releases.len(), 2);
        let first = result.releases.first().expect("first release");
        assert_eq!(first.provider, ProviderId::Torznab);
        assert_eq!(first.title, "Swarm Legal Test Clip 2026 1080p WEB-DL x264");
        assert!(first.is_magnet());
        assert_eq!(first.info_hash.expect("hash").to_hex(), FIXTURE_HASH);
        assert_eq!(first.size_bytes, Some(734_003_200));
        assert_eq!(first.seeders, Some(42));
        assert_eq!(first.leechers, Some(5));
        assert_eq!(first.category_ids, vec![2040]);
        assert_eq!(first.source_label.as_deref(), Some("Torznab"));
        assert_eq!(first.published_unix_secs, Some(1_798_286_400));

        let second = result.releases.get(1).expect("second release");
        assert_eq!(second.title, "Swarm Legal Test Movie 2026 2160p UHD BluRay");
        assert!(second.fetches_torrent_bytes());
        assert_eq!(second.info_hash, None);
        assert_eq!(second.size_bytes, Some(1_610_612_736));
        assert_eq!(second.seeders, Some(7));
        assert_eq!(second.leechers, Some(1));
        assert_eq!(second.category_ids, vec![2045, 2000]);
        assert!(second.published_unix_secs.is_some());
        let ReleaseSource::TorrentUrl(stored) = &second.source else {
            panic!("second fixture item must be an enclosure URL");
        };
        assert!(
            stored
                .query_pairs()
                .all(|(name, _)| !name.eq_ignore_ascii_case("apikey"))
        );
        assert!(same_origin(stored, &provider.base));

        let search_requests = server.requests();
        assert_eq!(search_requests.len(), 1);
        let request = search_requests.first().expect("search request");
        assert_eq!(request.path, "/");
        assert_eq!(query_value(request, "t"), Some("search"));
        assert_eq!(query_value(request, "q"), Some("legal"));
        assert_eq!(query_value(request, "limit"), Some("50"));
        assert_eq!(query_value(request, "offset"), Some("0"));
        assert_eq!(query_value(request, "apikey"), Some(TEST_KEY));

        // Magnet downloads never touch the network.
        let SearchDownload::Magnet(link) = provider
            .download(first, &cancel)
            .await
            .expect("magnet download")
        else {
            panic!("magnet release must resolve to a magnet");
        };
        assert_eq!(link.info_hash().to_hex(), FIXTURE_HASH);
        assert_eq!(server.requests().len(), 1);

        // Enclosure downloads fetch same-origin bytes and add the key only at
        // request time.
        let download = provider
            .download(second, &cancel)
            .await
            .expect("torrent download");
        let SearchDownload::Torrent(validated) = download else {
            panic!("enclosure must resolve to torrent bytes");
        };
        assert_eq!(validated.info_hash.to_hex(), FIXTURE_HASH);
        assert_eq!(validated.bytes.as_ref(), torrent_bytes);
        let all = server.requests();
        assert_eq!(all.len(), 2);
        let download_request = all.get(1).expect("download request");
        assert_eq!(
            download_request.path,
            "/torrents/swarm-legal-test-2.torrent"
        );
        assert_eq!(query_value(download_request, "apikey"), Some(TEST_KEY));
        assert!(
            stored
                .query_pairs()
                .all(|(name, _)| !name.eq_ignore_ascii_case("apikey"))
        );
        server.stop().await;
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn drops_hostile_items_and_resolves_entities_and_cdata() {
        let base = Arc::new(Mutex::new(String::new()));
        let holder = Arc::clone(&base);
        let server = StubServer::start(move |request| {
            let base = holder.lock().expect("base").clone();
            let query = query_value(request, "q").unwrap_or_default();
            let xml = match query {
                "hostile" => format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
<channel><title>Hostile Feed</title>
<item>
  <title>Valid &amp; Magnet</title>
  <link>{base}/details/1</link>
  <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:1111111111111111111111111111111111111111&amp;dn=Valid" />
  <torznab:attr name="SEEDERS" value="7" />
  <torznab:attr name="Leechers" value="-3" />
  <torznab:attr name="category" value="2040" />
  <torznab:attr name="CATEGORY" value="2040" />
  <torznab:attr name="category" value="bad" />
  <torznab:attr name="category" value="-1" />
  <torznab:attr name="category" value="2045" />
  <torznab:attr name="size" value="1234" />
</item>
<item>
  <title>Off Origin Enclosure</title>
  <enclosure url="http://127.0.0.1:9/torrents/x.torrent" length="10" type="application/x-bittorrent" />
</item>
<item>
  <title>Off Origin Link</title>
  <link>http://127.0.0.1:9/torrents/x.torrent</link>
</item>
<item>
  <title>Embedded Secret</title>
  <enclosure url="{base}/torrents/x.torrent?apikey=LEAK-VALUE" length="10" type="application/x-bittorrent" />
</item>
<item>
  <title>Mismatched Hash</title>
  <torznab:attr name="infohash" value="2222222222222222222222222222222222222222" />
  <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:3333333333333333333333333333333333333333" />
</item>
<item>
  <title>Invalid Hash</title>
  <torznab:attr name="infohash" value="not-a-hash" />
  <enclosure url="{base}/torrents/x.torrent" length="10" type="application/x-bittorrent" />
</item>
<item>
  <title>Negative Size</title>
  <torznab:attr name="size" value="-5" />
  <enclosure url="{base}/torrents/x.torrent" length="10" type="application/x-bittorrent" />
</item>
<item>
  <title>Huge Size</title>
  <torznab:attr name="size" value="9007199254740993" />
  <enclosure url="{base}/torrents/x.torrent" length="10" type="application/x-bittorrent" />
</item>
<item>
  <title><![CDATA[Safe <b>CDATA</b> Title]]></title>
  <enclosure url="{base}/torrents/cdata.torrent" length="99" type="application/x-bittorrent" />
  <torznab:attr name="magneturl" value="not-a-magnet" />
</item>
<item>
  <title>Wrong Attr Types</title>
  <enclosure url="{base}/torrents/attrs.torrent" length="12" type="application/x-bittorrent" />
  <torznab:attr name="seeders" value="many" />
  <torznab:attr name="leechers" value="-2" />
  <torznab:attr name="magneturl" value="javascript:alert(1)" />
  <torznab:attr name="infohash" value="" />
</item>
</channel></rss>"#
                ),
                "doctype" => String::from(
                    r#"<?xml version="1.0"?><!DOCTYPE rss [<!ENTITY xxe "boom">]><rss><channel></channel></rss>"#,
                ),
                "deep" => {
                    let open = "<a>".repeat(20);
                    let close = "</a>".repeat(20);
                    format!(
                        "<rss><channel><item><title>x</title>{open}{close}</item></channel></rss>"
                    )
                }
                "badxml" => String::from("<rss><channel><item></channel></rss>"),
                _ => String::new(),
            };
            StubResponse::xml(200, xml)
        })
        .await;
        *base.lock().expect("base") = server.base_url();
        let provider = provider_for(&server, true);
        let cancel = CancellationToken::new();
        let result = provider
            .search(search_request("hostile", 100), &cancel)
            .await
            .expect("search");
        let titles: Vec<&str> = result
            .releases
            .iter()
            .map(|release| release.title.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "Valid & Magnet",
                "Safe <b>CDATA</b> Title",
                "Wrong Attr Types"
            ]
        );
        let magnet = result.releases.first().expect("magnet release");
        assert!(magnet.is_magnet());
        assert_eq!(
            magnet.info_hash.expect("hash").to_hex(),
            "1111111111111111111111111111111111111111"
        );
        assert_eq!(magnet.seeders, Some(7));
        assert_eq!(magnet.leechers, None);
        assert_eq!(magnet.size_bytes, Some(1234));
        assert_eq!(magnet.category_ids, vec![2040, 2045]);
        let cdata = result.releases.get(1).expect("cdata release");
        assert!(cdata.fetches_torrent_bytes());
        assert_eq!(cdata.source_label.as_deref(), Some("Torznab"));
        let fallback = result.releases.get(2).expect("fallback release");
        assert!(fallback.fetches_torrent_bytes());
        assert_eq!(fallback.seeders, None);
        assert_eq!(fallback.leechers, None);
        assert_eq!(fallback.info_hash, None);
        let serialized = format!("{result:?}");
        assert!(!serialized.contains("LEAK-VALUE"));

        for (query, expected_reason) in [
            ("doctype", "invalid_response"),
            ("deep", "invalid_response"),
            ("badxml", "invalid_response"),
        ] {
            let error = provider
                .search(search_request(query, 10), &cancel)
                .await
                .expect_err("invalid xml");
            assert_eq!(error.reason, expected_reason, "{query}");
        }
        server.stop().await;
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn maps_xml_error_documents_statuses_and_cancellation() {
        let cancel = CancellationToken::new();

        let error_cases = [
            (
                r#"<error code="100" description="Incorrect user credentials" />"#,
                200,
                ProviderErrorKind::Failed,
                "unauthorized",
            ),
            (
                r#"<error code="500" description="Request limit reached" />"#,
                200,
                ProviderErrorKind::RateLimited,
                "rate_limited",
            ),
            (
                r#"<error code="201" description="Incorrect parameter" />"#,
                200,
                ProviderErrorKind::Failed,
                "invalid_request",
            ),
            (
                r#"<error code="900" description="Unknown" />"#,
                200,
                ProviderErrorKind::Failed,
                "provider_error",
            ),
        ];
        for (body, status, kind, reason) in error_cases {
            let body_owned = body.to_owned();
            let server =
                StubServer::start(move |_| StubResponse::xml(status, body_owned.clone())).await;
            let provider = provider_for(&server, false);
            let error = provider
                .search(search_request("legal", 10), &cancel)
                .await
                .expect_err("xml error");
            assert_eq!(error.kind, kind, "{body}");
            assert_eq!(error.reason, reason, "{body}");
            server.stop().await;
        }

        let status_cases = [
            (401, ProviderErrorKind::Failed, "unauthorized"),
            (403, ProviderErrorKind::Failed, "unauthorized"),
            (404, ProviderErrorKind::Failed, "not_found"),
            (400, ProviderErrorKind::Failed, "invalid_request"),
            (500, ProviderErrorKind::Unavailable, "server_error"),
            (503, ProviderErrorKind::Unavailable, "server_error"),
            (418, ProviderErrorKind::Failed, "http_status"),
        ];
        for (status, kind, reason) in status_cases {
            let server = StubServer::start(move |_| StubResponse::xml(status, "error")).await;
            let provider = provider_for(&server, false);
            let error = provider
                .search(search_request("legal", 10), &cancel)
                .await
                .expect_err("status");
            assert_eq!(error.kind, kind, "{status}");
            assert_eq!(error.reason, reason, "{status}");
            assert_eq!(server.requests().len(), 1);
            server.stop().await;
        }

        let server =
            StubServer::start(|_| StubResponse::xml(429, "<error/>").header("Retry-After", "12"))
                .await;
        let provider = provider_for(&server, false);
        let error = provider
            .search(search_request("legal", 10), &cancel)
            .await
            .expect_err("429");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited);
        assert_eq!(error.retry_after_secs, Some(12));
        assert_eq!(server.requests().len(), 1);
        server.stop().await;

        let server = StubServer::start(|_| StubResponse::text(200, "text/html", "<html/>")).await;
        let provider = provider_for(&server, false);
        let error = provider
            .search(search_request("legal", 10), &cancel)
            .await
            .expect_err("html");
        assert_eq!(error.reason, "invalid_content_type");
        server.stop().await;

        // Query validation happens before any request.
        let server = StubServer::start(|_| StubResponse::xml(200, CAPS_XML)).await;
        let provider = provider_for(&server, false);
        for (query, reason) in [
            ("   ", "empty"),
            ("bad\nquery", "control_character"),
            (&"x".repeat(crate::MAX_QUERY_CHARS + 1), "too_long"),
        ] {
            let error = provider
                .search(search_request(query, 10), &cancel)
                .await
                .expect_err("invalid query");
            assert_eq!(error.kind, ProviderErrorKind::InvalidQuery);
            assert_eq!(error.reason, reason);
        }
        assert!(server.requests().is_empty());
        server.stop().await;

        // Cross-origin redirects are never followed and never receive the key.
        let other = StubServer::start(|_| StubResponse::xml(200, CAPS_XML)).await;
        let location = format!("{}/api", other.base_url());
        let server =
            StubServer::start(move |_| StubResponse::xml(302, "").header("Location", &location))
                .await;
        let provider = provider_for(&server, true);
        let error = provider
            .search(search_request("legal", 10), &cancel)
            .await
            .expect_err("redirect");
        assert_eq!(error.reason, "redirect_rejected");
        assert!(other.requests().is_empty());
        other.stop().await;
        server.stop().await;

        // Closed loopback port -> unreachable.
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        drop(listener);
        let provider =
            provider_for_base(Url::parse(&format!("http://{addr}")).expect("url"), false);
        let error = provider
            .search(search_request("legal", 10), &CancellationToken::new())
            .await
            .expect_err("unreachable");
        assert_eq!(error.kind, ProviderErrorKind::Unavailable);
        assert_eq!(error.reason, "unreachable");

        // Cancellation aborts an in-flight request.
        let server =
            StubServer::start(|_| StubResponse::xml(200, CAPS_XML).delayed(Duration::from_secs(5)))
                .await;
        let provider = Arc::new(provider_for(&server, false));
        let cancel = CancellationToken::new();
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            cancel_clone.cancel();
        });
        let error = provider
            .search(search_request("legal", 10), &cancel)
            .await
            .expect_err("cancelled");
        assert_eq!(error.reason, "cancelled");
        server.stop().await;
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn download_validates_source_content_type_hash_and_errors() {
        let cancel = CancellationToken::new();
        let torrent_bytes: &'static [u8] =
            include_bytes!("../../../fixtures/prowlarr/download.torrent");
        let status_counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = Arc::clone(&status_counter);
        let handler: Arc<dyn Fn(&StubRequest) -> StubResponse + Send + Sync> =
            Arc::new(move |request| match request.path.as_str() {
                "/torrents/item.torrent" => match counter_clone.fetch_add(1, Ordering::SeqCst) {
                    0 => StubResponse::text(200, "text/html", "<html>nope</html>"),
                    1 => StubResponse::text(200, "application/x-bittorrent", "not bencode"),
                    3 => StubResponse::text(404, "text/plain", "missing"),
                    4 => StubResponse::xml(429, "<error/>").header("Retry-After", "12"),
                    5 => StubResponse::text(401, "text/plain", "denied"),
                    6 => StubResponse::text(500, "text/plain", "boom"),
                    _ => StubResponse::text(200, "application/x-bittorrent", torrent_bytes),
                },
                _ => StubResponse::text(404, "text/plain", "missing"),
            });
        let server = StubServer::start(move |request| handler(request)).await;
        let provider = provider_for(&server, true);

        // Off-origin stored URL is rejected before any request.
        let off_origin = SearchRelease {
            source: ReleaseSource::TorrentUrl(
                Url::parse("http://127.0.0.1:9/torrents/item.torrent").expect("url"),
            ),
            ..release_with_source(&provider, ReleaseSource::TorrentUrl(server.url()))
        };
        let error = provider
            .download(&off_origin, &cancel)
            .await
            .expect_err("off origin");
        assert_eq!(error.kind, ProviderErrorKind::DownloadFailed);
        assert_eq!(error.reason, "unsafe_url");
        assert!(server.requests().is_empty());

        // Stored URLs with embedded secret query parameters are rejected.
        let mut secret_url = same_origin_test_url(&provider, "/torrents/item.torrent");
        secret_url.set_query(Some("apikey=LEAK"));
        let secret_stored = SearchRelease {
            source: ReleaseSource::TorrentUrl(secret_url),
            ..release_with_source(&provider, ReleaseSource::TorrentUrl(server.url()))
        };
        let error = provider
            .download(&secret_stored, &cancel)
            .await
            .expect_err("secret stored");
        assert_eq!(error.reason, "unsafe_url");
        assert!(server.requests().is_empty());

        let base_release = release_with_source(&provider, ReleaseSource::TorrentUrl(server.url()));
        let expected = [
            (
                ProviderErrorKind::DownloadFailed,
                "invalid_content_type",
                None,
            ),
            (ProviderErrorKind::DownloadFailed, "invalid_torrent", None),
            (
                ProviderErrorKind::DownloadFailed,
                "info_hash_mismatch",
                None,
            ),
            (ProviderErrorKind::DownloadFailed, "not_found", None),
            (ProviderErrorKind::RateLimited, "rate_limited", Some(12)),
            (ProviderErrorKind::DownloadFailed, "unauthorized", None),
            (ProviderErrorKind::DownloadFailed, "http_status", None),
        ];
        for (kind, reason, retry_after) in expected {
            let mut release = base_release.clone();
            if reason == "info_hash_mismatch" {
                release.info_hash = Some(
                    "0123456789abcdef0123456789abcdef01234567"
                        .parse::<InfoHash>()
                        .expect("other"),
                );
            }
            let error = provider
                .download(&release, &cancel)
                .await
                .expect_err(reason);
            assert_eq!(error.kind, kind, "{reason}");
            assert_eq!(error.reason, reason);
            assert_eq!(error.retry_after_secs, retry_after, "{reason}");
        }
        let requests = server.requests();
        assert_eq!(requests.len(), 7);
        assert!(
            requests
                .iter()
                .all(|request| query_value(request, "apikey") == Some(TEST_KEY))
        );
        assert_eq!(status_counter.load(Ordering::SeqCst), 7);
        server.stop().await;

        // Magnet sources do not perform network requests.
        let magnet = SearchRelease {
            source: ReleaseSource::Magnet(
                MagnetLink::parse(&format!("magnet:?xt=urn:btih:{FIXTURE_HASH}")).expect("magnet"),
            ),
            ..release_with_source(&provider, ReleaseSource::TorrentUrl(provider.base.clone()))
        };
        let download = provider
            .download(&magnet, &CancellationToken::new())
            .await
            .expect("magnet");
        assert!(matches!(download, SearchDownload::Magnet(_)));
    }

    #[test]
    fn url_validation_rejects_embedded_secrets_and_credentials() {
        let network = SearchNetwork::default();
        let error =
            TorznabProvider::new("https://indexer.example/api?apikey=SECRET", None, &network)
                .expect_err("query rejected");
        assert_eq!(error.field, "torznab_url");
        assert_eq!(error.rule, "query_or_fragment");
        assert!(!error.to_string().contains("SECRET"));
        let error = TorznabProvider::new("https://user:pass@indexer.example/api", None, &network)
            .expect_err("credentials rejected");
        assert_eq!(error.rule, "credentials");
        assert!(!error.to_string().contains("pass"));
        let error = TorznabProvider::new("ftp://indexer.example/api", None, &network)
            .expect_err("scheme rejected");
        assert_eq!(error.rule, "scheme");
    }

    #[tokio::test]
    async fn rejects_malformed_oversized_and_oversized_field_input() {
        let oversized = "a".repeat(MAX_PROVIDER_RESPONSE_BYTES.saturating_add(1));
        let server = StubServer::start(move |_| StubResponse::xml(200, oversized.clone())).await;
        let provider = provider_for(&server, false);
        let cancel = CancellationToken::new();
        let error = provider
            .search(search_request("legal", 10), &cancel)
            .await
            .expect_err("oversized body");
        assert_eq!(error.reason, "response_too_large");
        server.stop().await;

        let base = Url::parse("https://torznab.invalid/api").expect("base");
        let error = parse_search_body(&base, b"<rss><channel>", 10).expect_err("malformed xml");
        assert_eq!(error.reason, "invalid_response");

        let long_url = format!(
            "https://torznab.invalid/download/1?x={}",
            "a".repeat(MAX_RESULT_URL_BYTES)
        );
        let xml = format!(
            r#"<rss version="2.0"><channel><item><title>Valid</title><link>{long_url}</link></item></channel></rss>"#
        );
        let releases = parse_search_body(&base, xml.as_bytes(), 10).expect("parse oversized url");
        assert_eq!(releases.len(), 0);

        let long_title = "T".repeat(MAX_TITLE_CHARS.saturating_add(200));
        let xml = format!(
            r#"<rss version="2.0"><channel><item><title>{long_title}</title><enclosure url="https://torznab.invalid/download/1.torrent" length="10" type="application/x-bittorrent" /></item></channel></rss>"#
        );
        let releases = parse_search_body(&base, xml.as_bytes(), 10).expect("parse oversized title");
        assert_eq!(releases.len(), 1);
        assert_eq!(
            releases.first().expect("release").title.chars().count(),
            MAX_TITLE_CHARS
        );
    }
}
