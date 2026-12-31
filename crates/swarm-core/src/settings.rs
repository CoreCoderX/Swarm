//! Typed application settings and their persistence over the `Store` seam.
//!
//! Settings are persisted as typed versioned JSON sections in the settings
//! table. Each section is validated after loading; a missing, malformed, or
//! out-of-range section falls back to its default with a warning that carries
//! only the section token (never stored values). Secrets never belong here:
//! `swarm-store` rejects keys that name secret material, and API keys live in
//! the OS keychain behind `SecretStore`.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use swarm_domain::{InfoHash, Rate};
use swarm_engine::{
    EngineConfig, ListenMode, MAX_RATE_BPS, RateLimits as EngineRateLimits,
    validate_interface_name, validate_proxy_url,
};
use swarm_store::Store;

use crate::actions::CompletionActions;
use crate::clock::LocalTime;
use crate::error::CoreError;
use crate::goals::SeedGoal;
use crate::mobile::MobileSettings;
use crate::queue::QueueLimits;
use crate::scheduler::SpeedSchedule;

/// Persisted settings key for queue limits (format version 1).
pub const SETTING_QUEUE_KEY: &str = "settings.queue.v1";
/// Persisted settings key for speed limits and schedule (format version 1).
pub const SETTING_SPEED_KEY: &str = "settings.speed.v1";
/// Persisted settings key for default seeding goal (format version 1).
pub const SETTING_SEEDING_KEY: &str = "settings.seeding.v1";
/// Persisted settings key for completion actions (format version 1).
pub const SETTING_COMPLETION_KEY: &str = "settings.completion.v1";
/// Persisted settings key for network and proxy settings (format version 1).
pub const SETTING_NETWORK_KEY: &str = "settings.network.v1";
/// Persisted settings key for download path settings (format version 1).
pub const SETTING_PATHS_KEY: &str = "settings.paths.v1";
/// Persisted settings key for advanced engine settings (format version 1).
pub const SETTING_ADVANCED_KEY: &str = "settings.advanced.v1";
/// Persisted settings key for desktop UI preferences (format version 1).
pub const SETTING_UI_KEY: &str = "settings.ui.v1";
/// Persisted settings key for the watch folder (format version 1).
pub const SETTING_WATCH_KEY: &str = "settings.watch.v1";
/// Persisted settings key for per-torrent seeding-goal overrides (version 1).
pub const SETTING_SEED_GOALS_KEY: &str = "settings.torrent_seed_goals.v1";
/// Persisted settings key for per-torrent transfer limit overrides (version 1).
pub const SETTING_TORRENT_LIMITS_KEY: &str = "settings.torrent_limits.v1";
/// Persisted settings key for search provider settings (format version 1).
pub const SETTING_SEARCH_KEY: &str = "settings.search.v1";
/// Persisted settings key for desktop shell integration (format version 1).
pub const SETTING_DESKTOP_KEY: &str = "settings.desktop.v1";
/// Persisted settings key for application updates (format version 1).
pub const SETTING_UPDATE_KEY: &str = "settings.update.v1";
/// Persisted settings key for mobile transfer restrictions (format version 1).
pub const SETTING_MOBILE_KEY: &str = "settings.mobile.v1";

/// Minimum accepted pending incoming handshake check budget.
pub const MIN_PENDING_HANDSHAKE_CHECKS: usize = 16;
/// Maximum accepted pending incoming handshake check budget.
pub const MAX_PENDING_HANDSHAKE_CHECKS: usize = 65_536;

/// Default alternate download limit (512 KiB/s).
pub const DEFAULT_ALT_DOWNLOAD_BPS: u64 = 512 * 1_024;
/// Default alternate upload limit (128 KiB/s).
pub const DEFAULT_ALT_UPLOAD_BPS: u64 = 128 * 1_024;

/// Session-wide upload and download limits.
///
/// A zero rate means unlimited; non-zero rates are capped at the engine's
/// [`MAX_RATE_BPS`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeedLimits {
    /// Download limit in bytes per second; zero is unlimited.
    pub download_bps: Rate,
    /// Upload limit in bytes per second; zero is unlimited.
    pub upload_bps: Rate,
}

impl SpeedLimits {
    /// Unlimited transfer rates.
    pub const UNLIMITED: Self = Self {
        download_bps: Rate::ZERO,
        upload_bps: Rate::ZERO,
    };

    /// Creates limits from download and upload rates.
    #[must_use]
    pub const fn new(download_bps: Rate, upload_bps: Rate) -> Self {
        Self {
            download_bps,
            upload_bps,
        }
    }

    /// Validates that both limits fit the engine's accepted range.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.download_bps.get() > MAX_RATE_BPS {
            return Err(CoreError::InvalidInput {
                field: "download_bps",
                rule: "out_of_range",
            });
        }
        if self.upload_bps.get() > MAX_RATE_BPS {
            return Err(CoreError::InvalidInput {
                field: "upload_bps",
                rule: "out_of_range",
            });
        }
        Ok(())
    }

    /// Converts these validated limits into the engine's rate-limit type.
    #[must_use]
    pub const fn to_engine(self) -> EngineRateLimits {
        EngineRateLimits::new(self.download_bps, self.upload_bps)
    }
}

/// Normal limits, alternate limits, and the weekly alternate-speed schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeedSettings {
    /// Limits used outside alternate-speed windows.
    pub normal: SpeedLimits,
    /// Limits used while an alternate-speed window is active.
    pub alternate: SpeedLimits,
    /// Weekly local-time schedule selecting the alternate limits.
    pub schedule: SpeedSchedule,
}

impl Default for SpeedSettings {
    fn default() -> Self {
        Self {
            normal: SpeedLimits::UNLIMITED,
            alternate: SpeedLimits::new(
                Rate::new(DEFAULT_ALT_DOWNLOAD_BPS),
                Rate::new(DEFAULT_ALT_UPLOAD_BPS),
            ),
            schedule: SpeedSchedule::default(),
        }
    }
}

impl SpeedSettings {
    /// Validates both limit sets and the schedule.
    pub fn validate(&self) -> Result<(), CoreError> {
        self.normal.validate()?;
        self.alternate.validate()?;
        self.schedule.validate()?;
        Ok(())
    }

    /// Returns the effective limits at `local` and whether they are the
    /// alternate limits.
    #[must_use]
    pub fn effective_at(&self, local: LocalTime) -> (SpeedLimits, bool) {
        if self.schedule.is_alt_active(local) {
            (self.alternate, true)
        } else {
            (self.normal, false)
        }
    }
}

/// Listener transport mode persisted in settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListenModeSetting {
    /// Listen on TCP and uTP, falling back to TCP when uTP cannot bind.
    #[default]
    TcpAndUtp,
    /// Listen on TCP only.
    TcpOnly,
}

impl ListenModeSetting {
    /// Converts to the engine's listener mode.
    #[must_use]
    pub const fn to_engine(self) -> ListenMode {
        match self {
            Self::TcpAndUtp => ListenMode::TcpAndUtp,
            Self::TcpOnly => ListenMode::TcpOnly,
        }
    }
}

/// Network, BitTorrent and proxy settings applied when the engine starts.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkSettings {
    /// Fixed listen port, or `None` for an ephemeral port.
    pub listen_port: Option<u16>,
    /// Listener transport mode.
    pub listen_mode: ListenModeSetting,
    /// Whether DHT is enabled (forced off while a proxy is configured).
    pub enable_dht: bool,
    /// Whether tracker announces are enabled.
    pub enable_trackers: bool,
    /// Whether local service discovery is enabled.
    pub enable_local_discovery: bool,
    /// Whether the listener requests UPnP port forwarding.
    pub enable_upnp: bool,
    /// Optional SOCKS5 proxy URL without credentials.
    pub proxy_url: Option<String>,
    /// Optional network interface name (Linux, macOS, or Windows).
    pub bind_device_name: Option<String>,
    /// When `true`, all traffic stops (active torrents pause) while the bound
    /// interface is not operationally up. Requires `bind_device_name`.
    #[serde(default)]
    pub kill_switch: bool,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            listen_port: None,
            listen_mode: ListenModeSetting::TcpAndUtp,
            enable_dht: true,
            enable_trackers: true,
            enable_local_discovery: true,
            enable_upnp: false,
            proxy_url: None,
            bind_device_name: None,
            kill_switch: false,
        }
    }
}

impl NetworkSettings {
    /// Validates port, proxy URL and interface name.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.listen_port == Some(0) {
            return Err(CoreError::InvalidInput {
                field: "listen_port",
                rule: "zero",
            });
        }
        if let Some(proxy) = &self.proxy_url {
            map_engine_validation(&validate_proxy_url(proxy))?;
        }
        if let Some(interface) = &self.bind_device_name {
            map_engine_validation(&validate_interface_name(interface))?;
        }
        if self.kill_switch && self.bind_device_name.is_none() {
            return Err(CoreError::InvalidInput {
                field: "kill_switch",
                rule: "interface_required",
            });
        }
        Ok(())
    }
}

fn map_engine_validation(result: &Result<(), swarm_engine::EngineError>) -> Result<(), CoreError> {
    match result {
        Ok(()) => Ok(()),
        Err(swarm_engine::EngineError::InvalidConfig { field, rule }) => {
            let field = match *field {
                "proxy_url" => "proxy_url",
                "bind_device_name" => "bind_device_name",
                _ => "network",
            };
            Err(CoreError::InvalidInput { field, rule })
        }
        Err(_) => Err(CoreError::InvalidInput {
            field: "network",
            rule: "invalid",
        }),
    }
}

/// Download path settings applied when the engine starts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PathsSettings {
    /// Default download root; `None` uses the platform default folder.
    pub download_root: Option<PathBuf>,
}

impl PathsSettings {
    /// Validates the download root when set.
    pub fn validate(&self) -> Result<(), CoreError> {
        if let Some(root) = &self.download_root {
            validate_setting_directory(root, "download_root")?;
        }
        Ok(())
    }
}

fn validate_setting_directory(path: &Path, field: &'static str) -> Result<(), CoreError> {
    let valid = !path.as_os_str().is_empty()
        && path.is_absolute()
        && path.to_str().is_some()
        && !path
            .components()
            .any(|component| matches!(component, Component::ParentDir));
    if valid {
        Ok(())
    } else {
        Err(CoreError::InvalidInput {
            field,
            rule: "invalid_root",
        })
    }
}

/// Theme preference persisted by the desktop UI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiTheme {
    /// Light scheme.
    #[default]
    Light,
    /// Dark scheme.
    Dark,
    /// AMOLED black scheme.
    Amoled,
}

/// Density preference persisted by the desktop UI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiDensity {
    /// Comfortable spacing.
    #[default]
    Comfortable,
    /// Compact spacing.
    Compact,
}

/// Layout direction preference persisted by the desktop UI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiDirection {
    /// Left-to-right layout.
    #[default]
    Ltr,
    /// Right-to-left layout.
    Rtl,
}

/// Desktop appearance preferences.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct UiSettings {
    /// Color theme.
    pub theme: UiTheme,
    /// Spacing density.
    pub density: UiDensity,
    /// Layout direction.
    pub direction: UiDirection,
}

/// Desktop shell integration preferences persisted as `settings.desktop.v1`.
///
/// The core stores and validates these values; the desktop shell applies
/// them through the operating system (login items and close-to-tray). Both
/// default off so the app never registers itself to start at login without
/// an explicit opt-in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct DesktopSettings {
    /// Whether the shell registers the app to launch at login.
    pub start_on_login: bool,
    /// Whether closing the main window hides it to the tray instead of exiting.
    pub hide_to_tray_on_close: bool,
}

/// Release channel followed by update checks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannel {
    /// Stable releases only.
    #[default]
    Stable,
    /// Beta releases (may include pre-releases).
    Beta,
}

/// Update preferences persisted as `settings.update.v1`.
///
/// Updates are off by default and checks run only after an explicit user
/// action. The channel selects which compile-time release endpoint is queried;
/// there is no fallback between channels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct UpdateSettings {
    /// Whether the user has enabled update checks.
    pub enabled: bool,
    /// Release channel queried when the user checks for updates.
    pub channel: UpdateChannel,
}

/// Advanced settings applied when the engine starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdvancedSettings {
    /// Maximum concurrent pending incoming handshake checks.
    pub max_pending_incoming_handshake_checks: usize,
}

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            max_pending_incoming_handshake_checks:
                swarm_engine::DEFAULT_MAX_PENDING_HANDSHAKE_CHECKS,
        }
    }
}

impl AdvancedSettings {
    /// Validates the pending handshake check budget.
    pub fn validate(&self) -> Result<(), CoreError> {
        if !(MIN_PENDING_HANDSHAKE_CHECKS..=MAX_PENDING_HANDSHAKE_CHECKS)
            .contains(&self.max_pending_incoming_handshake_checks)
        {
            return Err(CoreError::InvalidInput {
                field: "max_pending_incoming_handshake_checks",
                rule: "out_of_range",
            });
        }
        Ok(())
    }
}

/// Watch-folder settings: `.torrent` files dropped into `folder` are added
/// automatically (polled by the core while sampling).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct WatchSettings {
    /// Whether the watch folder is active.
    pub enabled: bool,
    /// Absolute path of the watched folder.
    pub folder: Option<PathBuf>,
    /// Optional explicit output folder for added torrents.
    pub output_folder: Option<PathBuf>,
}

impl WatchSettings {
    /// Validates the watched folder and output folder when set.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.enabled && self.folder.is_none() {
            return Err(CoreError::InvalidInput {
                field: "watch_folder",
                rule: "empty",
            });
        }
        if let Some(folder) = &self.folder {
            validate_setting_directory(folder, "watch_folder")?;
        }
        if let Some(output_folder) = &self.output_folder {
            validate_setting_directory(output_folder, "watch_output_folder")?;
        }
        Ok(())
    }
}

/// Search provider settings persisted as `settings.search.v1`.
///
/// Provider API keys never live here: Prowlarr and Torznab keys are stored
/// only in the OS keychain behind `SecretStore`. Internet Archive is enabled
/// by default; Torrents-CSV is off by default with a third-party notice in
/// the UI; Prowlarr and Torznab are optional and off by default.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct SearchSettings {
    /// Whether the built-in Torrents-CSV provider is enabled.
    pub torrents_csv_enabled: bool,
    /// Whether the built-in Internet Archive provider is enabled.
    pub internet_archive_enabled: bool,
    /// Whether the optional Prowlarr provider is enabled.
    pub prowlarr_enabled: bool,
    /// Optional validated Prowlarr base URL.
    pub prowlarr_url: Option<String>,
    /// Whether the optional generic Torznab provider is enabled.
    pub torznab_enabled: bool,
    /// Optional validated generic Torznab endpoint URL.
    pub torznab_url: Option<String>,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            torrents_csv_enabled: false,
            internet_archive_enabled: true,
            prowlarr_enabled: false,
            prowlarr_url: None,
            torznab_enabled: false,
            torznab_url: None,
        }
    }
}

impl SearchSettings {
    /// Validates configured URLs and requires a URL for every enabled keyed
    /// provider.
    ///
    /// URLs must be `http(s)` with a host, without credentials, query string,
    /// or fragment; the strict URL check also rejects embedded secret
    /// parameters such as `?apikey=`.
    pub fn validate(&self) -> Result<(), CoreError> {
        validate_search_url("prowlarr_url", self.prowlarr_url.as_deref())?;
        validate_search_url("torznab_url", self.torznab_url.as_deref())?;
        if self.prowlarr_enabled && self.prowlarr_url.is_none() {
            return Err(CoreError::InvalidInput {
                field: "prowlarr_url",
                rule: "required",
            });
        }
        if self.torznab_enabled && self.torznab_url.is_none() {
            return Err(CoreError::InvalidInput {
                field: "torznab_url",
                rule: "required",
            });
        }
        Ok(())
    }
}

fn validate_search_url(field: &'static str, url: Option<&str>) -> Result<(), CoreError> {
    let Some(url) = url else {
        return Ok(());
    };
    swarm_search::validate_provider_url(field, url)
        .map(|_| ())
        .map_err(|error| CoreError::InvalidInput {
            field: error.field,
            rule: error.rule,
        })
}

/// Complete typed application settings owned by the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    /// Active-slot queue limits.
    pub queue: QueueLimits,
    /// Transfer limits and alternate-speed schedule.
    pub speed: SpeedSettings,
    /// Default seeding goal applied to torrents without an override.
    pub seeding: SeedGoal,
    /// Actions requested when a torrent completes.
    pub completion: CompletionActions,
    /// Network, BitTorrent and proxy settings (applied at engine start).
    pub network: NetworkSettings,
    /// Download path settings (applied at engine start).
    pub paths: PathsSettings,
    /// Advanced engine settings (applied at engine start).
    pub advanced: AdvancedSettings,
    /// Desktop appearance preferences.
    pub ui: UiSettings,
    /// Watch-folder ingestion settings.
    pub watch: WatchSettings,
    /// Search provider settings.
    pub search: SearchSettings,
    /// Desktop shell integration preferences.
    pub desktop: DesktopSettings,
    /// Application update preferences.
    pub update: UpdateSettings,
    /// Mobile transfer restrictions (Wi-Fi only, battery aware).
    pub mobile: MobileSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            queue: QueueLimits::default(),
            speed: SpeedSettings::default(),
            seeding: SeedGoal::none(),
            completion: CompletionActions::default(),
            network: NetworkSettings::default(),
            paths: PathsSettings::default(),
            advanced: AdvancedSettings::default(),
            ui: UiSettings::default(),
            watch: WatchSettings::default(),
            search: SearchSettings::default(),
            desktop: DesktopSettings::default(),
            update: UpdateSettings::default(),
            mobile: MobileSettings::default(),
        }
    }
}

impl AppSettings {
    /// Validates every setting before it is applied or persisted.
    pub fn validate(&self) -> Result<(), CoreError> {
        self.queue.validate()?;
        self.speed.validate()?;
        self.seeding.validate()?;
        self.completion.validate()?;
        self.network.validate()?;
        self.paths.validate()?;
        self.advanced.validate()?;
        self.watch.validate()?;
        self.search.validate()?;
        self.mobile.validate()?;
        Ok(())
    }
}

/// Builds an engine configuration from persisted settings.
///
/// `download_root` is the resolved download folder (settings override or
/// platform default) and `persistence_dir` is the engine persistence folder.
/// Network, proxy, interface, and advanced options are applied here; changing
/// them takes effect at the next application start.
#[must_use]
pub fn engine_config_from_settings(
    settings: &AppSettings,
    download_root: &Path,
    persistence_dir: Option<&Path>,
) -> EngineConfig {
    let mut config = EngineConfig::new(download_root);
    config.persistence_dir = persistence_dir.map(Path::to_path_buf);
    let port = settings.network.listen_port.unwrap_or(0);
    config.listen_addr = std::net::SocketAddr::from(([0, 0, 0, 0], port));
    config.listen_mode = settings.network.listen_mode.to_engine();
    config.enable_dht = settings.network.enable_dht;
    config.enable_trackers = settings.network.enable_trackers;
    config.enable_local_discovery = settings.network.enable_local_discovery;
    config.enable_upnp = settings.network.enable_upnp;
    config.max_pending_incoming_handshake_checks =
        settings.advanced.max_pending_incoming_handshake_checks;
    config.proxy_url.clone_from(&settings.network.proxy_url);
    config
        .bind_device_name
        .clone_from(&settings.network.bind_device_name);
    config.rate_limits = settings.speed.normal.to_engine();
    config
}

/// Loads and persists typed settings over the `Store` seam.
#[derive(Debug, Clone, Copy, Default)]
pub struct SettingsService;

impl SettingsService {
    /// Creates a settings service.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Loads every settings section, falling back to defaults for missing or
    /// invalid sections.
    ///
    /// Storage failures are returned; malformed stored values are replaced by
    /// defaults and logged with only the section token.
    pub async fn load(&self, store: &dyn Store) -> Result<AppSettings, CoreError> {
        let queue_section = load_section::<QueueLimits>(store, SETTING_QUEUE_KEY, "queue").await?;
        let queue = match queue_section {
            Some(limits) if limits.validate().is_ok() => limits,
            Some(_) => invalid_section("queue", QueueLimits::default()),
            None => QueueLimits::default(),
        };
        let speed_section =
            load_section::<SpeedSettings>(store, SETTING_SPEED_KEY, "speed").await?;
        let speed = match speed_section {
            Some(speed) if speed.validate().is_ok() => speed,
            Some(_) => invalid_section("speed", SpeedSettings::default()),
            None => SpeedSettings::default(),
        };
        let seeding_section =
            load_section::<SeedGoal>(store, SETTING_SEEDING_KEY, "seeding").await?;
        let seeding = match seeding_section {
            Some(goal) if goal.validate().is_ok() => goal,
            Some(_) => invalid_section("seeding", SeedGoal::none()),
            None => SeedGoal::none(),
        };
        let completion_section =
            load_section::<CompletionActions>(store, SETTING_COMPLETION_KEY, "completion").await?;
        let completion = match completion_section {
            Some(actions) if actions.validate().is_ok() => actions,
            Some(_) => invalid_section("completion", CompletionActions::default()),
            None => CompletionActions::default(),
        };
        let network_section =
            load_section::<NetworkSettings>(store, SETTING_NETWORK_KEY, "network").await?;
        let network = match network_section {
            Some(network) if network.validate().is_ok() => network,
            Some(_) => invalid_section("network", NetworkSettings::default()),
            None => NetworkSettings::default(),
        };
        let paths_section =
            load_section::<PathsSettings>(store, SETTING_PATHS_KEY, "paths").await?;
        let paths = match paths_section {
            Some(paths) if paths.validate().is_ok() => paths,
            Some(_) => invalid_section("paths", PathsSettings::default()),
            None => PathsSettings::default(),
        };
        let advanced_section =
            load_section::<AdvancedSettings>(store, SETTING_ADVANCED_KEY, "advanced").await?;
        let advanced = match advanced_section {
            Some(advanced) if advanced.validate().is_ok() => advanced,
            Some(_) => invalid_section("advanced", AdvancedSettings::default()),
            None => AdvancedSettings::default(),
        };
        let ui_section = load_section::<UiSettings>(store, SETTING_UI_KEY, "ui").await?;
        let ui = ui_section.unwrap_or_default();
        let watch_section =
            load_section::<WatchSettings>(store, SETTING_WATCH_KEY, "watch").await?;
        let watch = match watch_section {
            Some(watch) if watch.validate().is_ok() => watch,
            Some(_) => invalid_section("watch", WatchSettings::default()),
            None => WatchSettings::default(),
        };
        let search_section =
            load_section::<SearchSettings>(store, SETTING_SEARCH_KEY, "search").await?;
        let search = match search_section {
            Some(search) if search.validate().is_ok() => search,
            Some(_) => invalid_section("search", SearchSettings::default()),
            None => SearchSettings::default(),
        };
        let desktop_section =
            load_section::<DesktopSettings>(store, SETTING_DESKTOP_KEY, "desktop").await?;
        let desktop = desktop_section.unwrap_or_default();
        let update_section =
            load_section::<UpdateSettings>(store, SETTING_UPDATE_KEY, "update").await?;
        let update = match update_section {
            Some(update) => update,
            None => invalid_section("update", UpdateSettings::default()),
        };
        let mobile_section =
            load_section::<MobileSettings>(store, SETTING_MOBILE_KEY, "mobile").await?;
        let mobile = match mobile_section {
            Some(mobile) if mobile.validate().is_ok() => mobile,
            Some(_) => invalid_section("mobile", MobileSettings::default()),
            None => MobileSettings::default(),
        };
        Ok(AppSettings {
            queue,
            speed,
            seeding,
            completion,
            network,
            paths,
            advanced,
            ui,
            watch,
            search,
            desktop,
            update,
            mobile,
        })
    }

    /// Validates and persists the queue limits.
    pub async fn save_queue(
        &self,
        store: &dyn Store,
        limits: &QueueLimits,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        limits.validate()?;
        write_section(store, SETTING_QUEUE_KEY, "queue", limits, updated_at_ms).await
    }

    /// Validates and persists the speed settings.
    pub async fn save_speed(
        &self,
        store: &dyn Store,
        speed: &SpeedSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        speed.validate()?;
        write_section(store, SETTING_SPEED_KEY, "speed", speed, updated_at_ms).await
    }

    /// Validates and persists the default seeding goal.
    pub async fn save_seeding(
        &self,
        store: &dyn Store,
        goal: &SeedGoal,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        goal.validate()?;
        write_section(store, SETTING_SEEDING_KEY, "seeding", goal, updated_at_ms).await
    }

    /// Validates and persists the completion actions.
    pub async fn save_completion(
        &self,
        store: &dyn Store,
        actions: &CompletionActions,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        actions.validate()?;
        write_section(
            store,
            SETTING_COMPLETION_KEY,
            "completion",
            actions,
            updated_at_ms,
        )
        .await
    }

    /// Validates and persists the network settings.
    pub async fn save_network(
        &self,
        store: &dyn Store,
        network: &NetworkSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        network.validate()?;
        write_section(
            store,
            SETTING_NETWORK_KEY,
            "network",
            network,
            updated_at_ms,
        )
        .await
    }

    /// Validates and persists the paths settings.
    pub async fn save_paths(
        &self,
        store: &dyn Store,
        paths: &PathsSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        paths.validate()?;
        write_section(store, SETTING_PATHS_KEY, "paths", paths, updated_at_ms).await
    }

    /// Validates and persists the advanced settings.
    pub async fn save_advanced(
        &self,
        store: &dyn Store,
        advanced: &AdvancedSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        advanced.validate()?;
        write_section(
            store,
            SETTING_ADVANCED_KEY,
            "advanced",
            advanced,
            updated_at_ms,
        )
        .await
    }

    /// Persists the UI appearance preferences.
    pub async fn save_ui(
        &self,
        store: &dyn Store,
        ui: &UiSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        write_section(store, SETTING_UI_KEY, "ui", ui, updated_at_ms).await
    }

    /// Validates and persists the watch-folder settings.
    pub async fn save_watch(
        &self,
        store: &dyn Store,
        watch: &WatchSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        watch.validate()?;
        write_section(store, SETTING_WATCH_KEY, "watch", watch, updated_at_ms).await
    }

    /// Validates and persists the search provider settings.
    pub async fn save_search(
        &self,
        store: &dyn Store,
        search: &SearchSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        search.validate()?;
        write_section(store, SETTING_SEARCH_KEY, "search", search, updated_at_ms).await
    }

    /// Persists the application update preferences.
    pub async fn save_update(
        &self,
        store: &dyn Store,
        update: &UpdateSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        write_section(store, SETTING_UPDATE_KEY, "update", update, updated_at_ms).await
    }

    /// Validates and persists mobile transfer restrictions.
    pub async fn save_mobile(
        &self,
        store: &dyn Store,
        mobile: &MobileSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        mobile.validate()?;
        write_section(store, SETTING_MOBILE_KEY, "mobile", mobile, updated_at_ms).await
    }

    /// Persists the desktop shell integration preferences.
    pub async fn save_desktop(
        &self,
        store: &dyn Store,
        desktop: &DesktopSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        write_section(
            store,
            SETTING_DESKTOP_KEY,
            "desktop",
            desktop,
            updated_at_ms,
        )
        .await
    }

    /// Loads persisted per-torrent seeding-goal overrides keyed by info hash.
    ///
    /// Invalid keys and invalid goals are ignored so a corrupted entry cannot
    /// prevent startup.
    pub async fn load_seed_goal_overrides(
        &self,
        store: &dyn Store,
    ) -> Result<BTreeMap<InfoHash, SeedGoal>, CoreError> {
        let raw = store.get_setting(SETTING_SEED_GOALS_KEY).await?;
        let Some(raw) = raw else {
            return Ok(BTreeMap::new());
        };
        let Ok(parsed) = serde_json::from_str::<BTreeMap<String, SeedGoal>>(&raw) else {
            tracing::warn!(
                section = "seed_goals",
                rule = "invalid_value",
                "ignoring invalid stored settings section"
            );
            return Ok(BTreeMap::new());
        };
        let mut overrides = BTreeMap::new();
        for (key, goal) in parsed {
            if goal.validate().is_ok()
                && let Ok(info_hash) = key.parse::<InfoHash>()
            {
                overrides.insert(info_hash, goal);
            }
        }
        Ok(overrides)
    }

    /// Persists per-torrent seeding-goal overrides.
    pub async fn save_seed_goal_overrides(
        &self,
        store: &dyn Store,
        overrides: &BTreeMap<InfoHash, SeedGoal>,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        let mut encoded: BTreeMap<String, SeedGoal> = BTreeMap::new();
        for (info_hash, goal) in overrides {
            goal.validate()?;
            encoded.insert(info_hash.to_hex(), *goal);
        }
        write_section(
            store,
            SETTING_SEED_GOALS_KEY,
            "seed_goals",
            &encoded,
            updated_at_ms,
        )
        .await
    }

    /// Loads persisted per-torrent transfer limit overrides.
    ///
    /// Entries with invalid keys or limits are ignored.
    pub async fn load_torrent_limits(
        &self,
        store: &dyn Store,
    ) -> Result<BTreeMap<InfoHash, SpeedLimits>, CoreError> {
        let raw = store.get_setting(SETTING_TORRENT_LIMITS_KEY).await?;
        let Some(raw) = raw else {
            return Ok(BTreeMap::new());
        };
        let Ok(parsed) = serde_json::from_str::<BTreeMap<String, SpeedLimits>>(&raw) else {
            tracing::warn!(
                section = "torrent_limits",
                rule = "invalid_value",
                "ignoring invalid stored settings section"
            );
            return Ok(BTreeMap::new());
        };
        let mut limits = BTreeMap::new();
        for (key, value) in parsed {
            if value.validate().is_ok()
                && !(value.download_bps.get() == 0 && value.upload_bps.get() == 0)
                && let Ok(info_hash) = key.parse::<InfoHash>()
            {
                limits.insert(info_hash, value);
            }
        }
        Ok(limits)
    }

    /// Persists per-torrent transfer limit overrides.
    pub async fn save_torrent_limits(
        &self,
        store: &dyn Store,
        limits: &BTreeMap<InfoHash, SpeedLimits>,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        let mut encoded: BTreeMap<String, SpeedLimits> = BTreeMap::new();
        for (info_hash, value) in limits {
            value.validate()?;
            if value.download_bps.get() == 0 && value.upload_bps.get() == 0 {
                continue;
            }
            encoded.insert(info_hash.to_hex(), *value);
        }
        write_section(
            store,
            SETTING_TORRENT_LIMITS_KEY,
            "torrent_limits",
            &encoded,
            updated_at_ms,
        )
        .await
    }
}

async fn load_section<T: DeserializeOwned>(
    store: &dyn Store,
    key: &'static str,
    section: &'static str,
) -> Result<Option<T>, CoreError> {
    let raw = store.get_setting(key).await?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    if let Ok(value) = serde_json::from_str::<T>(&raw) {
        Ok(Some(value))
    } else {
        tracing::warn!(
            section,
            rule = "invalid_value",
            "ignoring invalid stored settings section"
        );
        Ok(None)
    }
}

async fn write_section<T: Serialize + ?Sized>(
    store: &dyn Store,
    key: &'static str,
    section: &'static str,
    value: &T,
    updated_at_ms: u64,
) -> Result<(), CoreError> {
    let json = serde_json::to_string(value).map_err(|_| CoreError::Encode { section })?;
    store
        .set_setting(key, &json, updated_at_ms)
        .await
        .map_err(CoreError::Store)
}

fn invalid_section<T>(section: &'static str, fallback: T) -> T {
    tracing::warn!(
        section,
        rule = "invalid_value",
        "ignoring invalid stored settings section"
    );
    fallback
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use swarm_domain::Rate;
    use swarm_store::{SqliteStore, Store};

    use super::{
        AppSettings, CompletionActions, CoreError, DesktopSettings, QueueLimits,
        SETTING_COMPLETION_KEY, SETTING_DESKTOP_KEY, SETTING_QUEUE_KEY, SETTING_SEARCH_KEY,
        SETTING_SEEDING_KEY, SETTING_SPEED_KEY, SETTING_UPDATE_KEY, SearchSettings, SeedGoal,
        SettingsService, SpeedLimits, SpeedSettings, UpdateChannel, UpdateSettings,
    };
    use crate::clock::{LocalTime, Weekday};
    use crate::goals::SeedGoalAction;
    use crate::scheduler::{DaySet, SpeedSchedule};

    #[test]
    fn defaults_are_valid_and_alternate_schedule_is_off() {
        let settings = AppSettings::default();
        assert_eq!(settings.validate(), Ok(()));
        assert_eq!(settings.queue, QueueLimits::new(3, 3));
        assert_eq!(settings.speed.normal, SpeedLimits::UNLIMITED);
        assert_eq!(
            settings.speed.alternate,
            SpeedLimits::new(Rate::new(512 * 1_024), Rate::new(128 * 1_024))
        );
        assert!(!settings.speed.schedule.enabled);
        assert_eq!(settings.seeding, SeedGoal::none());
        assert!(settings.completion.notify);
        assert!(settings.completion.run_program.is_none());
    }

    #[test]
    fn speed_settings_select_alternate_limits_within_the_window() {
        let speed = SpeedSettings {
            normal: SpeedLimits::new(Rate::new(9_000), Rate::new(8_000)),
            alternate: SpeedLimits::new(Rate::new(1_000), Rate::new(500)),
            schedule: SpeedSchedule {
                enabled: true,
                days: DaySet::WEEKDAYS,
                start_minute: 9 * 60,
                end_minute: 17 * 60,
            },
        };
        assert_eq!(speed.validate(), Ok(()));
        let inside = LocalTime::new(Weekday::Monday, 12, 0).expect("local");
        let (limits, alternate) = speed.effective_at(inside);
        assert!(alternate);
        assert_eq!(limits, speed.alternate);
        let outside = LocalTime::new(Weekday::Monday, 8, 59).expect("local");
        let (limits, alternate) = speed.effective_at(outside);
        assert!(!alternate);
        assert_eq!(limits, speed.normal);
    }

    #[test]
    fn validation_rejects_out_of_range_rates_and_empty_schedule_days() {
        let bad_rate = SpeedLimits::new(Rate::new(swarm_engine::MAX_RATE_BPS + 1), Rate::ZERO);
        assert_eq!(
            bad_rate.validate(),
            Err(CoreError::InvalidInput {
                field: "download_bps",
                rule: "out_of_range"
            })
        );
        let bad_upload = SpeedLimits::new(Rate::ZERO, Rate::new(swarm_engine::MAX_RATE_BPS + 1));
        assert_eq!(
            bad_upload.validate(),
            Err(CoreError::InvalidInput {
                field: "upload_bps",
                rule: "out_of_range"
            })
        );
        let bad_schedule = SpeedSettings {
            schedule: SpeedSchedule {
                enabled: true,
                days: DaySet::NONE,
                start_minute: 0,
                end_minute: 60,
            },
            ..SpeedSettings::default()
        };
        assert_eq!(
            bad_schedule.validate(),
            Err(CoreError::InvalidInput {
                field: "days",
                rule: "empty"
            })
        );
    }

    #[tokio::test]
    async fn settings_round_trip_through_the_store() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        let empty = service.load(&store).await.expect("empty load");
        assert_eq!(empty, AppSettings::default());

        let queue = QueueLimits::new(7, 2);
        let speed = SpeedSettings {
            normal: SpeedLimits::new(Rate::new(800_000), Rate::new(200_000)),
            alternate: SpeedLimits::new(Rate::new(100_000), Rate::new(20_000)),
            schedule: SpeedSchedule {
                enabled: true,
                days: DaySet::WEEKEND,
                start_minute: 1_320,
                end_minute: 360,
            },
        };
        let seeding = SeedGoal {
            ratio: Some(swarm_domain::Ratio::from_hundredths(250).expect("2.50")),
            time_minutes: Some(120),
            action: SeedGoalAction::Remove,
        };
        let completion = CompletionActions {
            notify: false,
            open_folder: true,
            run_program: Some(crate::actions::ProgramAction {
                program: "notify-send".to_owned(),
                args: vec!["Swarm".to_owned(), "done".to_owned()],
            }),
        };
        service
            .save_queue(&store, &queue, 10)
            .await
            .expect("save queue");
        service
            .save_speed(&store, &speed, 20)
            .await
            .expect("save speed");
        service
            .save_seeding(&store, &seeding, 30)
            .await
            .expect("save seeding");
        service
            .save_completion(&store, &completion, 40)
            .await
            .expect("save completion");

        let loaded = service.load(&store).await.expect("load");
        assert_eq!(
            loaded,
            AppSettings {
                queue,
                speed,
                seeding,
                completion,
                ..AppSettings::default()
            }
        );
        for key in [
            SETTING_QUEUE_KEY,
            SETTING_SPEED_KEY,
            SETTING_SEEDING_KEY,
            SETTING_COMPLETION_KEY,
        ] {
            assert!(store.get_setting(key).await.expect("read").is_some());
        }
    }

    #[tokio::test]
    async fn invalid_stored_sections_fall_back_to_defaults_without_logging_values() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        store
            .set_setting(
                SETTING_QUEUE_KEY,
                r#"{"maxActiveDownloads":0,"maxActiveSeeds":2}"#,
                1,
            )
            .await
            .expect("write invalid limits");
        store
            .set_setting(SETTING_SPEED_KEY, r#"{"normal":{"downloadBps":9000000000,"uploadBps":0},"alternate":{"downloadBps":0,"uploadBps":0},"schedule":{"enabled":false,"days":127,"startMinute":0,"endMinute":0}}"#, 2)
            .await
            .expect("write invalid speed");
        store
            .set_setting(SETTING_SEEDING_KEY, "null", 3)
            .await
            .expect("write malformed seeding");
        store
            .set_setting(
                SETTING_COMPLETION_KEY,
                r#"{"notify":true,"openFolder":false,"runProgram":{"program":"","args":[]}}"#,
                4,
            )
            .await
            .expect("write invalid completion");
        let loaded = service.load(&store).await.expect("load");
        assert_eq!(loaded, AppSettings::default());
    }

    #[tokio::test]
    async fn invalid_settings_are_rejected_before_reaching_the_store() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        let bad_limits = QueueLimits::new(0, 1);
        assert!(matches!(
            service.save_queue(&store, &bad_limits, 1).await,
            Err(CoreError::InvalidInput {
                field: "max_active_downloads",
                rule: "zero"
            })
        ));
        assert_eq!(
            store.list_settings().await.expect("list"),
            BTreeMap::default()
        );

        let bad_goal = SeedGoal {
            time_minutes: Some(0),
            ..SeedGoal::none()
        };
        assert!(matches!(
            service.save_seeding(&store, &bad_goal, 1).await,
            Err(CoreError::InvalidInput {
                field: "time_minutes",
                rule: "zero"
            })
        ));
        let bad_completion = CompletionActions {
            run_program: Some(crate::actions::ProgramAction {
                program: String::new(),
                args: Vec::new(),
            }),
            ..CompletionActions::default()
        };
        assert!(matches!(
            service.save_completion(&store, &bad_completion, 1).await,
            Err(CoreError::InvalidInput {
                field: "program",
                rule: "empty"
            })
        ));
    }

    #[test]
    fn search_settings_default_to_internet_archive_only() {
        let search = SearchSettings::default();
        assert!(!search.torrents_csv_enabled);
        assert!(search.internet_archive_enabled);
        assert!(!search.prowlarr_enabled);
        assert!(search.prowlarr_url.is_none());
        assert!(!search.torznab_enabled);
        assert!(search.torznab_url.is_none());
        assert_eq!(search.validate(), Ok(()));
    }

    #[test]
    fn search_settings_validate_urls_and_require_them_when_enabled() {
        let valid = SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: false,
            prowlarr_enabled: true,
            prowlarr_url: Some("https://prowlarr.example.test".to_owned()),
            torznab_enabled: true,
            torznab_url: Some("http://127.0.0.1:9696/torznab".to_owned()),
        };
        assert_eq!(valid.validate(), Ok(()));

        let missing_url = SearchSettings {
            prowlarr_enabled: true,
            prowlarr_url: None,
            ..SearchSettings::default()
        };
        assert!(matches!(
            missing_url.validate(),
            Err(CoreError::InvalidInput {
                field: "prowlarr_url",
                rule: "required"
            })
        ));
        let missing_torznab_url = SearchSettings {
            torznab_enabled: true,
            torznab_url: None,
            ..SearchSettings::default()
        };
        assert!(matches!(
            missing_torznab_url.validate(),
            Err(CoreError::InvalidInput {
                field: "torznab_url",
                rule: "required"
            })
        ));

        for (url, rule) in [
            ("ftp://prowlarr.example.test", "scheme"),
            ("https://user:pass@prowlarr.example.test", "credentials"),
            (
                "https://prowlarr.example.test/?apikey=secret",
                "query_or_fragment",
            ),
            ("https://prowlarr.example.test/#frag", "query_or_fragment"),
            (" https://prowlarr.example.test", "whitespace"),
            ("not a url", "invalid"),
        ] {
            let bad = SearchSettings {
                prowlarr_url: Some(url.to_owned()),
                ..SearchSettings::default()
            };
            assert!(
                matches!(
                    bad.validate(),
                    Err(CoreError::InvalidInput {
                        field: "prowlarr_url",
                        rule: matched,
                    }) if matched == rule
                ),
                "URL {url:?} should fail with rule {rule}"
            );
        }
        let long_url = format!("https://example.test/{}", "a".repeat(2_100));
        let too_long = SearchSettings {
            torznab_url: Some(long_url),
            ..SearchSettings::default()
        };
        assert_eq!(
            too_long.validate(),
            Err(CoreError::InvalidInput {
                field: "torznab_url",
                rule: "too_long"
            })
        );
    }

    #[tokio::test]
    async fn search_settings_round_trip_and_invalid_sections_fall_back() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        let search = SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: false,
            prowlarr_enabled: true,
            prowlarr_url: Some("https://prowlarr.example.test".to_owned()),
            torznab_enabled: true,
            torznab_url: Some("https://torznab.example.test/api".to_owned()),
        };
        service
            .save_search(&store, &search, 10)
            .await
            .expect("save search");
        let raw = store
            .get_setting(SETTING_SEARCH_KEY)
            .await
            .expect("read search")
            .expect("search persisted");
        assert!(!raw.to_lowercase().contains("api_key"));
        let loaded = service.load(&store).await.expect("load");
        assert_eq!(loaded.search, search);

        let invalid = r#"{"prowlarrEnabled":true,"prowlarrUrl":null}"#;
        store
            .set_setting(SETTING_SEARCH_KEY, invalid, 20)
            .await
            .expect("write invalid search");
        let loaded = service.load(&store).await.expect("load fallback");
        assert_eq!(loaded.search, SearchSettings::default());

        let malformed = r#"{"prowlarrEnabled":"yes"}"#;
        store
            .set_setting(SETTING_SEARCH_KEY, malformed, 30)
            .await
            .expect("write malformed search");
        let loaded = service.load(&store).await.expect("load malformed fallback");
        assert_eq!(loaded.search, SearchSettings::default());
    }

    #[tokio::test]
    async fn desktop_settings_round_trip_and_invalid_sections_fall_back() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        let defaults = AppSettings::default();
        assert_eq!(defaults.desktop, DesktopSettings::default());
        assert!(!defaults.desktop.start_on_login);
        assert!(!defaults.desktop.hide_to_tray_on_close);

        let desktop = DesktopSettings {
            start_on_login: true,
            hide_to_tray_on_close: true,
        };
        service
            .save_desktop(&store, &desktop, 10)
            .await
            .expect("save desktop");
        let loaded = service.load(&store).await.expect("load");
        assert_eq!(loaded.desktop, desktop);
        assert_eq!(
            loaded,
            AppSettings {
                desktop,
                ..AppSettings::default()
            }
        );

        store
            .set_setting(SETTING_DESKTOP_KEY, r#"{"startOnLogin":"yes"}"#, 20)
            .await
            .expect("write malformed desktop");
        let loaded = service.load(&store).await.expect("load malformed");
        assert_eq!(loaded.desktop, DesktopSettings::default());

        store
            .set_setting(
                SETTING_DESKTOP_KEY,
                r#"{"startOnLogin":true,"unknownField":1}"#,
                30,
            )
            .await
            .expect("write unknown field desktop");
        let loaded = service.load(&store).await.expect("load unknown field");
        assert_eq!(loaded.desktop, DesktopSettings::default());
    }

    #[tokio::test]
    async fn update_settings_default_off_and_round_trip_with_fallbacks() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        let defaults = AppSettings::default();
        assert_eq!(defaults.update, UpdateSettings::default());
        assert!(!defaults.update.enabled);
        assert_eq!(defaults.update.channel, UpdateChannel::Stable);

        let update = UpdateSettings {
            enabled: true,
            channel: UpdateChannel::Beta,
        };
        service
            .save_update(&store, &update, 10)
            .await
            .expect("save update");
        let raw = store
            .get_setting(SETTING_UPDATE_KEY)
            .await
            .expect("read update")
            .expect("update persisted");
        assert_eq!(raw, r#"{"enabled":true,"channel":"beta"}"#);
        let loaded = service.load(&store).await.expect("load");
        assert_eq!(loaded.update, update);

        store
            .set_setting(SETTING_UPDATE_KEY, r#"{"enabled":"yes"}"#, 20)
            .await
            .expect("write malformed update");
        let loaded = service.load(&store).await.expect("load malformed");
        assert_eq!(loaded.update, UpdateSettings::default());

        store
            .set_setting(
                SETTING_UPDATE_KEY,
                r#"{"enabled":true,"unknownField":1}"#,
                30,
            )
            .await
            .expect("write unknown field update");
        let loaded = service.load(&store).await.expect("load unknown field");
        assert_eq!(loaded.update, UpdateSettings::default());

        store
            .set_setting(SETTING_UPDATE_KEY, r#"{"channel":"nightly"}"#, 40)
            .await
            .expect("write unknown channel");
        let loaded = service.load(&store).await.expect("load unknown channel");
        assert_eq!(loaded.update, UpdateSettings::default());
    }

    #[tokio::test]
    async fn saving_invalid_search_settings_fails_without_overwriting() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        let bad = SearchSettings {
            torznab_enabled: true,
            torznab_url: None,
            ..SearchSettings::default()
        };
        assert_eq!(
            service.save_search(&store, &bad, 1).await,
            Err(CoreError::InvalidInput {
                field: "torznab_url",
                rule: "required"
            })
        );
        assert!(
            store
                .get_setting(SETTING_SEARCH_KEY)
                .await
                .expect("read")
                .is_none()
        );
    }
}
