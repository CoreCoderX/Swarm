//! Engine configuration, add options, and caller-input validation.

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Component, Path, PathBuf};
#[cfg(any(test, feature = "testing"))]
use std::time::Duration;

use librqbit::limits::LimitsConfig;
use swarm_domain::{FileIndex, MagnetLink, Rate};
use url::Url;

use crate::error::EngineError;
use crate::types::FilePriority;

/// Largest rate limit accepted by the engine, in bytes per second.
///
/// librqbit stores rate limits as `NonZeroU32`.
pub const MAX_RATE_BPS: u64 = 4_294_967_295;

/// Maximum number of caller-supplied tracker URLs per add request.
pub const MAX_ADD_TRACKERS: usize = 32;

/// Maximum accepted length of one tracker URL in bytes.
pub const MAX_TRACKER_URL_BYTES: usize = 2_048;

/// Maximum accepted length of a torrent download URL in bytes.
pub const MAX_TORRENT_URL_BYTES: usize = 4_096;

/// Maximum accepted length of a network interface name in bytes.
pub const MAX_INTERFACE_NAME_BYTES: usize = 64;

/// Maximum accepted length of a SOCKS5 proxy URL in bytes.
pub const MAX_PROXY_URL_BYTES: usize = 2_048;

/// Minimum accepted explicit piece length for torrent creation (16 KiB).
pub const MIN_CREATE_PIECE_LENGTH: u32 = 16 * 1_024;

/// Maximum accepted explicit piece length for torrent creation (16 MiB).
pub const MAX_CREATE_PIECE_LENGTH: u32 = 16 * 1_024 * 1_024;

/// Default pending incoming handshake check budget for public swarms.
///
/// ADR-0002 raises this from librqbit's default of 256 because public-swarm
/// handshakes were starved under concurrent incoming connections.
pub const DEFAULT_MAX_PENDING_HANDSHAKE_CHECKS: usize = 4_096;

/// Default address the listener binds to (all interfaces, ephemeral port).
const DEFAULT_LISTEN_ADDR: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);

/// Session-level upload and download limits.
///
/// A zero rate means unlimited. Non-zero rates are capped at [`MAX_RATE_BPS`]
/// because the backend represents them as a `u32`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RateLimits {
    /// Download rate in bytes per second; zero is unlimited.
    pub download_bps: Rate,
    /// Upload rate in bytes per second; zero is unlimited.
    pub upload_bps: Rate,
}

impl RateLimits {
    /// Unlimited upload and download.
    pub const UNLIMITED: Self = Self {
        download_bps: Rate::ZERO,
        upload_bps: Rate::ZERO,
    };

    /// Creates transfer limits from download and upload rates.
    #[must_use]
    pub const fn new(download_bps: Rate, upload_bps: Rate) -> Self {
        Self {
            download_bps,
            upload_bps,
        }
    }

    /// Validates that both limits fit in the backend's `u32` range.
    pub fn validate(&self) -> Result<(), EngineError> {
        if self.download_bps.get() > MAX_RATE_BPS {
            return Err(EngineError::InvalidConfig {
                field: "rate_limits.download_bps",
                rule: "out_of_range",
            });
        }
        if self.upload_bps.get() > MAX_RATE_BPS {
            return Err(EngineError::InvalidConfig {
                field: "rate_limits.upload_bps",
                rule: "out_of_range",
            });
        }
        Ok(())
    }

    /// Converts validated limits into the backend representation.
    pub(crate) fn to_backend(self) -> LimitsConfig {
        LimitsConfig {
            download_bps: limit_to_nonzero(self.download_bps),
            upload_bps: limit_to_nonzero(self.upload_bps),
        }
    }
}

fn limit_to_nonzero(rate: Rate) -> Option<NonZeroU32> {
    u32::try_from(rate.get()).ok().and_then(NonZeroU32::new)
}

/// Transport listener mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ListenMode {
    /// Listen on TCP only.
    TcpOnly,
    /// Listen on TCP and uTP, falling back to TCP when uTP cannot bind.
    #[default]
    TcpAndUtp,
}

/// Configuration for one [`crate::LibrqbitEngine`] session.
#[derive(Debug, Clone, PartialEq, Eq)]
// The engine configuration mirrors the backend's independent session switches
// one-to-one; grouping them into enums would obscure what is being configured.
#[allow(clippy::struct_excessive_bools)]
pub struct EngineConfig {
    /// Root directory for torrent downloads. Must be absolute.
    pub download_root: PathBuf,
    /// Directory for session, fastresume, and DHT persistence.
    ///
    /// When unset, no session persistence or DHT persistence is written.
    pub persistence_dir: Option<PathBuf>,
    /// Address the peer listener binds to.
    pub listen_addr: SocketAddr,
    /// Listener transport mode.
    pub listen_mode: ListenMode,
    /// Whether the DHT is enabled.
    pub enable_dht: bool,
    /// Whether tracker announces are enabled.
    pub enable_trackers: bool,
    /// Whether local service discovery is enabled.
    pub enable_local_discovery: bool,
    /// Whether the listener requests UPnP port forwarding.
    pub enable_upnp: bool,
    /// Maximum concurrent pending incoming handshake checks.
    pub max_pending_incoming_handshake_checks: usize,
    /// Session transfer limits.
    pub rate_limits: RateLimits,
    /// Optional SOCKS5 proxy URL (`socks5://host:port` or `socks5h://host:port`).
    ///
    /// Credentials are rejected here so proxy secrets never travel through
    /// persisted settings. When set, the engine fails closed: the peer
    /// listener (TCP, uTP, UPnP), DHT, local service discovery, and UDP
    /// trackers are all disabled, peer connections go through the proxy over
    /// TCP, and HTTP(S) tracker and metadata requests use the proxy client.
    /// `socks5h://` resolves remote hostnames at the proxy.
    pub proxy_url: Option<String>,
    /// Optional network interface name for interface binding.
    ///
    /// Supported on Linux and macOS through the socket bind-device option and
    /// on Windows through `IP_UNICAST_IF`/`IPV6_UNICAST_IF` plus local address
    /// binding for HTTP clients (ADR-0013).
    pub bind_device_name: Option<String>,
    /// Test-only override that permits loopback targets for inline engine
    /// tests. Never available in production builds (`test` or `testing`
    /// feature only).
    #[cfg(any(test, feature = "testing"))]
    pub allow_private_test_network: bool,
    /// Test-only override for the tracker refresh interval.
    ///
    /// The soak harness uses this to recover quickly after a simulated swarm
    /// flap. Never available in production builds (`test` or `testing` feature
    /// only).
    #[cfg(any(test, feature = "testing"))]
    pub force_tracker_interval: Option<Duration>,
}

impl EngineConfig {
    /// Creates a configuration with the Swarm defaults.
    ///
    /// DHT, tracker announces, local service discovery, and TCP+uTP are on;
    /// UPnP is off; rates are unlimited; the listener binds an ephemeral port
    /// on all IPv4 interfaces. Persistence is off until
    /// [`EngineConfig::persistence_dir`] is set.
    #[must_use]
    pub fn new(download_root: impl Into<PathBuf>) -> Self {
        Self {
            download_root: download_root.into(),
            persistence_dir: None,
            listen_addr: DEFAULT_LISTEN_ADDR,
            listen_mode: ListenMode::default(),
            enable_dht: true,
            enable_trackers: true,
            enable_local_discovery: true,
            enable_upnp: false,
            max_pending_incoming_handshake_checks: DEFAULT_MAX_PENDING_HANDSHAKE_CHECKS,
            rate_limits: RateLimits::UNLIMITED,
            proxy_url: None,
            bind_device_name: None,
            #[cfg(any(test, feature = "testing"))]
            allow_private_test_network: false,
            #[cfg(any(test, feature = "testing"))]
            force_tracker_interval: None,
        }
    }

    /// Validates every configuration field before a session is started.
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_directory(&self.download_root).map_err(|()| EngineError::InvalidConfig {
            field: "download_root",
            rule: "invalid_root",
        })?;
        if let Some(persistence_dir) = &self.persistence_dir {
            validate_directory(persistence_dir).map_err(|()| EngineError::InvalidConfig {
                field: "persistence_dir",
                rule: "invalid_root",
            })?;
        }
        if self.max_pending_incoming_handshake_checks == 0 {
            return Err(EngineError::InvalidConfig {
                field: "max_pending_incoming_handshake_checks",
                rule: "zero",
            });
        }
        if let Some(proxy_url) = &self.proxy_url {
            validate_proxy_url(proxy_url)?;
        }
        if let Some(interface) = &self.bind_device_name {
            validate_interface_name(interface)?;
        }
        self.rate_limits.validate()
    }
}

/// Validates a SOCKS5 proxy URL without credentials.
pub fn validate_proxy_url(raw: &str) -> Result<(), EngineError> {
    let invalid = |rule: &'static str| EngineError::InvalidConfig {
        field: "proxy_url",
        rule,
    };
    if raw.is_empty() {
        return Err(invalid("empty"));
    }
    if raw.len() > MAX_PROXY_URL_BYTES {
        return Err(invalid("too_long"));
    }
    if raw
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(invalid("invalid_character"));
    }
    let parsed = Url::parse(raw).map_err(|_| invalid("unparseable"))?;
    match parsed.scheme() {
        "socks5" | "socks5h" => {}
        _ => return Err(invalid("scheme")),
    }
    if parsed.host().is_none() {
        return Err(invalid("missing_host"));
    }
    if parsed.port().is_none() {
        return Err(invalid("missing_port"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(invalid("credentials"));
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return Err(invalid("path"));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(invalid("extra_component"));
    }
    Ok(())
}

/// Validates a network interface name for interface binding.
pub fn validate_interface_name(raw: &str) -> Result<(), EngineError> {
    let invalid = |rule: &'static str| EngineError::InvalidConfig {
        field: "bind_device_name",
        rule,
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(invalid("empty"));
    }
    if trimmed.len() > MAX_INTERFACE_NAME_BYTES {
        return Err(invalid("too_long"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(invalid("invalid_character"));
    }
    if trimmed != raw {
        return Err(invalid("whitespace"));
    }
    Ok(())
}

/// Checks that a configured directory is absolute, non-empty, UTF-8, and free
/// of parent-directory components.
pub(crate) fn validate_directory(path: &Path) -> Result<(), ()> {
    if path.as_os_str().is_empty() || !path.is_absolute() || path.to_str().is_none() {
        return Err(());
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(());
    }
    Ok(())
}

/// Where a torrent's metadata comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TorrentSource {
    /// Raw bytes of a `.torrent` file.
    TorrentFile(Vec<u8>),
    /// A validated magnet link.
    Magnet(MagnetLink),
    /// An HTTP or HTTPS URL serving a `.torrent` file.
    Url(String),
}

impl From<MagnetLink> for TorrentSource {
    fn from(link: MagnetLink) -> Self {
        Self::Magnet(link)
    }
}

impl From<Vec<u8>> for TorrentSource {
    fn from(bytes: Vec<u8>) -> Self {
        Self::TorrentFile(bytes)
    }
}

/// Which files of a torrent should be downloaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FileSelection {
    /// Download every file in the torrent.
    #[default]
    All,
    /// Download only the listed zero-based file indices.
    Selected(Vec<FileIndex>),
}

impl FileSelection {
    /// Validates the selection against a torrent's file count.
    ///
    /// Returns `Ok(None)` for [`FileSelection::All`], or a sorted, duplicate-free
    /// list of `usize` indices ready for the backend. `Selected` rejects empty
    /// lists (`empty`), duplicates (`duplicate`), and indices outside
    /// `0..file_count` (`out_of_range`).
    pub fn validate(&self, file_count: usize) -> Result<Option<Vec<usize>>, EngineError> {
        match self {
            Self::All => Ok(None),
            Self::Selected(indices) => {
                if indices.is_empty() {
                    return Err(EngineError::InvalidSelection { rule: "empty" });
                }
                let mut unique = BTreeSet::new();
                for index in indices {
                    if !unique.insert(*index) {
                        return Err(EngineError::InvalidSelection { rule: "duplicate" });
                    }
                }
                for index in indices {
                    if index.as_usize() >= file_count {
                        return Err(EngineError::InvalidSelection {
                            rule: "out_of_range",
                        });
                    }
                }
                Ok(Some(unique.into_iter().map(FileIndex::as_usize).collect()))
            }
        }
    }
}

/// Options applied when adding a torrent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddOptions {
    /// Initial file selection. Defaults to all files.
    ///
    /// Mutually exclusive with [`AddOptions::file_priorities`]; when priority
    /// tiers are provided, files with [`FilePriority::Skip`] are not selected.
    pub file_selection: FileSelection,
    /// Initial per-file priority tiers in metadata order.
    ///
    /// When set, the length must match the torrent's file count and
    /// `Skip` files are excluded from the selected set. `High`, `Normal`, and
    /// `Low` files are downloaded in that tier order.
    pub file_priorities: Option<Vec<FilePriority>>,
    /// Explicit output folder.
    ///
    /// When set, torrent files are written directly below this directory (no
    /// torrent-name subfolder). When unset, multi-file torrents use a
    /// sanitized single-component subfolder below the engine download root,
    /// and single-file torrents land directly in the download root.
    pub output_folder: Option<PathBuf>,
    /// Whether the torrent starts paused after its initial check.
    pub paused: bool,
    /// Additional validated tracker URLs merged with trackers from the
    /// torrent metadata or magnet link.
    pub trackers: Vec<String>,
    /// Per-torrent transfer limits applied when the torrent is added.
    pub rate_limits: RateLimits,
}

impl AddOptions {
    /// Validates the output folder, tracker list, and selection shape.
    ///
    /// File-index range checking needs the torrent's file count and happens
    /// when the torrent is added.
    pub fn validate(&self) -> Result<(), EngineError> {
        if let Some(output_folder) = &self.output_folder {
            validate_directory(output_folder).map_err(|()| EngineError::InvalidOutputFolder {
                rule: "invalid_root",
            })?;
        }
        self.rate_limits.validate()?;
        let trackers = validate_trackers(&self.trackers)?;
        if let FileSelection::Selected(indices) = &self.file_selection {
            if self.file_priorities.is_some() {
                return Err(EngineError::InvalidSelection {
                    rule: "priority_conflict",
                });
            }
            if indices.is_empty() {
                return Err(EngineError::InvalidSelection { rule: "empty" });
            }
            let mut seen = BTreeSet::new();
            for index in indices {
                if !seen.insert(*index) {
                    return Err(EngineError::InvalidSelection { rule: "duplicate" });
                }
            }
        }
        drop(trackers);
        Ok(())
    }

    /// Returns the deduplicated, normalized tracker URLs for this request.
    pub(crate) fn validated_trackers(&self) -> Result<Vec<String>, EngineError> {
        validate_trackers(&self.trackers)
    }
}

/// Options applied when previewing a torrent source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviewOptions {
    /// Explicit output folder; when unset the engine resolves its default.
    pub output_folder: Option<PathBuf>,
    /// Additional validated tracker URLs merged into the preview.
    pub trackers: Vec<String>,
}

impl PreviewOptions {
    /// Validates the output folder and tracker list.
    pub fn validate(&self) -> Result<(), EngineError> {
        if let Some(output_folder) = &self.output_folder {
            validate_directory(output_folder).map_err(|()| EngineError::InvalidOutputFolder {
                rule: "invalid_root",
            })?;
        }
        let trackers = validate_trackers(&self.trackers)?;
        drop(trackers);
        Ok(())
    }

    pub(crate) fn to_add_options(&self) -> AddOptions {
        AddOptions {
            file_selection: FileSelection::All,
            file_priorities: None,
            output_folder: self.output_folder.clone(),
            paused: true,
            trackers: self.trackers.clone(),
            rate_limits: RateLimits::UNLIMITED,
        }
    }
}

/// Validates, normalizes, and deduplicates caller-supplied tracker URLs.
pub fn validate_trackers(trackers: &[String]) -> Result<Vec<String>, EngineError> {
    if trackers.len() > MAX_ADD_TRACKERS {
        return Err(EngineError::InvalidTracker { rule: "too_many" });
    }
    let mut normalized: Vec<String> = Vec::new();
    for tracker in trackers {
        let url =
            normalize_tracker(tracker).map_err(|rule| EngineError::InvalidTracker { rule })?;
        if !normalized.iter().any(|existing| existing == &url) {
            normalized.push(url);
        }
    }
    Ok(normalized)
}

fn normalize_tracker(raw: &str) -> Result<String, &'static str> {
    if raw.is_empty() {
        return Err("empty");
    }
    if raw.len() > MAX_TRACKER_URL_BYTES {
        return Err("too_long");
    }
    if raw
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err("invalid_character");
    }
    let parsed = Url::parse(raw).map_err(|_| "unparseable")?;
    match parsed.scheme() {
        "http" | "https" => {}
        "udp" => {
            if parsed.port().is_none() {
                return Err("missing_port");
            }
        }
        _ => return Err("scheme"),
    }
    if parsed.host().is_none() {
        return Err("missing_host");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("credentials");
    }
    Ok(parsed.to_string())
}

/// Validates and parses an HTTP(S) URL serving `.torrent` metadata.
pub(crate) fn validate_torrent_url(raw: &str) -> Result<Url, EngineError> {
    if raw.is_empty() {
        return Err(EngineError::InvalidUrl { rule: "empty" });
    }
    if raw.len() > MAX_TORRENT_URL_BYTES {
        return Err(EngineError::InvalidUrl { rule: "too_long" });
    }
    if raw
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(EngineError::InvalidUrl {
            rule: "invalid_character",
        });
    }
    let parsed = Url::parse(raw).map_err(|_| EngineError::InvalidUrl {
        rule: "unparseable",
    })?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return Err(EngineError::InvalidUrl { rule: "scheme" }),
    }
    if parsed.host_str().is_none() {
        return Err(EngineError::InvalidUrl {
            rule: "missing_host",
        });
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(EngineError::InvalidUrl {
            rule: "credentials",
        });
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::path::PathBuf;

    use swarm_domain::{FileIndex, Rate};

    use super::{
        AddOptions, EngineConfig, FileSelection, ListenMode, MAX_RATE_BPS, RateLimits,
        TorrentSource, validate_interface_name, validate_proxy_url, validate_torrent_url,
        validate_trackers,
    };
    use crate::error::EngineError;
    use swarm_domain::MagnetLink;

    fn absolute_root() -> PathBuf {
        std::env::temp_dir().join("swarm-engine-config-tests")
    }

    #[test]
    fn defaults_match_the_engine_decisions() {
        let config = EngineConfig::new(absolute_root());
        assert!(config.enable_dht);
        assert!(config.enable_trackers);
        assert!(config.enable_local_discovery);
        assert!(!config.enable_upnp);
        assert_eq!(config.listen_mode, ListenMode::TcpAndUtp);
        assert_eq!(config.listen_addr, SocketAddr::from(([0, 0, 0, 0], 0)));
        assert_eq!(config.rate_limits, RateLimits::UNLIMITED);
        assert_eq!(config.max_pending_incoming_handshake_checks, 4_096);
        assert!(config.persistence_dir.is_none());
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn rejects_invalid_roots_and_directories() {
        let mut config = EngineConfig::new("relative/downloads");
        assert_eq!(
            config.validate(),
            Err(EngineError::InvalidConfig {
                field: "download_root",
                rule: "invalid_root"
            })
        );

        config.download_root = absolute_root().join("..").join("escape");
        assert_eq!(
            config.validate(),
            Err(EngineError::InvalidConfig {
                field: "download_root",
                rule: "invalid_root"
            })
        );

        config.download_root = absolute_root();
        config.persistence_dir = Some(PathBuf::new());
        assert_eq!(
            config.validate(),
            Err(EngineError::InvalidConfig {
                field: "persistence_dir",
                rule: "invalid_root"
            })
        );
    }

    #[test]
    fn validates_pending_checks_and_rate_limits() {
        let mut config = EngineConfig::new(absolute_root());
        config.max_pending_incoming_handshake_checks = 0;
        assert_eq!(
            config.validate(),
            Err(EngineError::InvalidConfig {
                field: "max_pending_incoming_handshake_checks",
                rule: "zero"
            })
        );

        config.max_pending_incoming_handshake_checks = 1;
        config.rate_limits = RateLimits::new(Rate::new(MAX_RATE_BPS + 1), Rate::ZERO);
        assert_eq!(
            config.validate(),
            Err(EngineError::InvalidConfig {
                field: "rate_limits.download_bps",
                rule: "out_of_range"
            })
        );
        config.rate_limits = RateLimits::new(Rate::ZERO, Rate::new(MAX_RATE_BPS + 1));
        assert_eq!(
            config.validate(),
            Err(EngineError::InvalidConfig {
                field: "rate_limits.upload_bps",
                rule: "out_of_range"
            })
        );
        config.rate_limits = RateLimits::new(Rate::new(MAX_RATE_BPS), Rate::new(1));
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn proxy_and_interface_rules_reject_credentials_bad_schemes_and_whitespace() {
        assert_eq!(validate_proxy_url("socks5://127.0.0.1:1080"), Ok(()));
        assert_eq!(validate_proxy_url("socks5h://proxy.example:1080"), Ok(()));
        assert_eq!(
            validate_proxy_url("http://127.0.0.1:8080"),
            Err(EngineError::InvalidConfig {
                field: "proxy_url",
                rule: "scheme"
            })
        );
        assert_eq!(
            validate_proxy_url("socks5://user:pass@127.0.0.1:1080"),
            Err(EngineError::InvalidConfig {
                field: "proxy_url",
                rule: "credentials"
            })
        );
        assert_eq!(
            validate_proxy_url("socks5://127.0.0.1"),
            Err(EngineError::InvalidConfig {
                field: "proxy_url",
                rule: "missing_port"
            })
        );
        assert_eq!(
            validate_proxy_url("socks5://127.0.0.1:1080/path"),
            Err(EngineError::InvalidConfig {
                field: "proxy_url",
                rule: "path"
            })
        );
        assert_eq!(validate_interface_name("eth0"), Ok(()));
        assert_eq!(
            validate_interface_name(" eth0"),
            Err(EngineError::InvalidConfig {
                field: "bind_device_name",
                rule: "whitespace"
            })
        );
        assert_eq!(
            validate_interface_name(""),
            Err(EngineError::InvalidConfig {
                field: "bind_device_name",
                rule: "empty"
            })
        );
        let mut config = EngineConfig::new(absolute_root());
        config.proxy_url = Some("socks5://127.0.0.1:1080".to_owned());
        assert_eq!(config.validate(), Ok(()));
        config.bind_device_name = Some("eth0".to_owned());
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn selection_validation_sorts_deduplicates_and_rejects_bad_input() {
        assert_eq!(FileSelection::All.validate(0), Ok(None));
        assert_eq!(
            FileSelection::Selected(vec![]).validate(3),
            Err(EngineError::InvalidSelection { rule: "empty" })
        );
        assert_eq!(
            FileSelection::Selected(vec![FileIndex::new(0), FileIndex::new(0)]).validate(3),
            Err(EngineError::InvalidSelection { rule: "duplicate" })
        );
        assert_eq!(
            FileSelection::Selected(vec![FileIndex::new(3)]).validate(3),
            Err(EngineError::InvalidSelection {
                rule: "out_of_range"
            })
        );
        assert_eq!(
            FileSelection::Selected(vec![FileIndex::new(2), FileIndex::new(0)]).validate(3),
            Ok(Some(vec![0, 2]))
        );
    }

    #[test]
    fn validates_output_folder_and_trackers() {
        let relative = AddOptions {
            output_folder: Some(PathBuf::from("relative")),
            ..AddOptions::default()
        };
        assert_eq!(
            relative.validate(),
            Err(EngineError::InvalidOutputFolder {
                rule: "invalid_root"
            })
        );

        let valid = AddOptions {
            output_folder: Some(absolute_root()),
            trackers: vec!["udp://tracker.example:6969/announce".to_owned()],
            ..AddOptions::default()
        };
        assert_eq!(valid.validate(), Ok(()));
    }

    #[test]
    fn tracker_rules_cover_schemes_credentials_and_limits() {
        assert_eq!(
            validate_trackers(&[String::new()]),
            Err(EngineError::InvalidTracker { rule: "empty" })
        );
        let too_many = vec!["http://tracker.example/announce".to_owned(); 33];
        assert_eq!(
            validate_trackers(&too_many),
            Err(EngineError::InvalidTracker { rule: "too_many" })
        );
        assert_eq!(
            validate_trackers(&["javascript:alert(1)".to_owned()]),
            Err(EngineError::InvalidTracker { rule: "scheme" })
        );
        assert_eq!(
            validate_trackers(&["udp://tracker.example/announce".to_owned()]),
            Err(EngineError::InvalidTracker {
                rule: "missing_port"
            })
        );
        assert_eq!(
            validate_trackers(&["http://user:pass@tracker.example/announce".to_owned()]),
            Err(EngineError::InvalidTracker {
                rule: "credentials"
            })
        );
        assert_eq!(
            validate_trackers(&[
                "http://tracker.example/announce".to_owned(),
                "http://tracker.example/announce".to_owned(),
            ]),
            Ok(vec!["http://tracker.example/announce".to_owned()])
        );
    }

    #[test]
    fn url_rules_cover_schemes_hosts_credentials_and_length() {
        assert!(validate_torrent_url("https://example.invalid/file.torrent").is_ok());
        assert!(validate_torrent_url("http://127.0.0.1:8080/file.torrent").is_ok());
        assert_eq!(
            validate_torrent_url(""),
            Err(EngineError::InvalidUrl { rule: "empty" })
        );
        assert_eq!(
            validate_torrent_url("magnet:?xt=urn:btih:abc"),
            Err(EngineError::InvalidUrl { rule: "scheme" })
        );
        assert_eq!(
            validate_torrent_url("http://user:pass@example.invalid/file.torrent"),
            Err(EngineError::InvalidUrl {
                rule: "credentials"
            })
        );
        assert_eq!(
            validate_torrent_url("http://example.invalid/with space"),
            Err(EngineError::InvalidUrl {
                rule: "invalid_character"
            })
        );
        let long = format!("https://example.invalid/{}", "a".repeat(4_096));
        assert_eq!(
            validate_torrent_url(&long),
            Err(EngineError::InvalidUrl { rule: "too_long" })
        );
    }

    #[test]
    fn torrent_sources_construct_from_owned_inputs() {
        let link =
            MagnetLink::parse("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567")
                .expect("valid magnet");
        assert_eq!(
            TorrentSource::from(link.clone()),
            TorrentSource::Magnet(link)
        );
        assert_eq!(
            TorrentSource::from(vec![1, 2, 3]),
            TorrentSource::TorrentFile(vec![1, 2, 3])
        );
    }
}
