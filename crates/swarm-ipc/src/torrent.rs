//! Torrent, settings, label, and creation DTOs for the Phase 3 commands.
//!
//! DTOs are flat and camelCase so the generated TypeScript bindings stay
//! ergonomic: identifiers and paths are strings, byte counts and rates are
//! JSON numbers (safe integers, `u64` mapped to `number`), and closed enums are
//! lowercase token strings validated by the conversion functions below.
//! Domain and core errors map onto the canonical [`AppError`] envelope with
//! stable field/rule tokens and never include raw backend text.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use swarm_core::{
    AddTorrentRequest, AdvancedSettings, AppSettings, CompletionActions, CoreError,
    CreateTorrentRequest, CreatedTorrent, DaySet, FilePriority, FileSelection, GlobalStats,
    LabelSummary, ListenModeSetting, NetworkSettings, PathsSettings, PeerSnapshot, PieceMap,
    ProgramAction, QueueLimits, SeedGoal, SeedGoalAction, SpeedLimits, SpeedSample, SpeedSchedule,
    SpeedSettings, TorrentPreview, TorrentSnapshot, TorrentSource, TrackerAnnounceState,
    TrackerStatusSnapshot, UiSettings, WatchSettings,
};
use swarm_domain::{
    AppError, CODE_INTERNAL, CODE_INVALID_MAGNET, CODE_TORRENT_EXISTS, CODE_TORRENT_NOT_FOUND,
    InfoHash, MESSAGE_INTERNAL, MESSAGE_INVALID_MAGNET, MESSAGE_TORRENT_EXISTS,
    MESSAGE_TORRENT_NOT_FOUND, MagnetLink, RATIO_MAX_HUNDREDTHS, Ratio, TorrentState,
};
use swarm_engine::{
    PeerConnectionKind, PeerState, TorrentFile as EngineTorrentFile, TorrentStats, WebSeedSnapshot,
    WebSeedState,
};
use swarm_store::StoreError;

use crate::desktop::{DesktopSettingsDto, desktop_to_dto};
use crate::mobile::{MobileSettingsDto, mobile_settings_to_dto};
use crate::playback::playback_core_error;
use crate::search::{SearchSettingsDto, search_core_error, search_settings_to_dto};
use crate::update::{UpdateSettingsDto, update_settings_to_dto};

/// Maximum number of bytes accepted for an in-memory `.torrent` file.
pub const MAX_TORRENT_FILE_DTO_BYTES: usize = 16 * 1024 * 1024;

/// Converts a [`CoreError`] into the canonical IPC error envelope.
#[must_use]
pub fn core_error(error: &CoreError) -> AppError {
    if let Some(error) = search_core_error(error) {
        return error;
    }
    if let Some(error) = playback_core_error(error) {
        return error;
    }
    match error {
        CoreError::InvalidInput { field, rule } => AppError::invalid_request(field, rule),
        CoreError::TorrentNotFound { info_hash } => {
            AppError::new(CODE_TORRENT_NOT_FOUND, MESSAGE_TORRENT_NOT_FOUND)
                .with_detail("info_hash", info_hash.to_hex())
        }
        CoreError::TorrentExists { info_hash } => {
            AppError::new(CODE_TORRENT_EXISTS, MESSAGE_TORRENT_EXISTS)
                .with_detail("info_hash", info_hash.to_hex())
        }
        CoreError::Engine(engine_error) => engine_error.to_app_error(),
        CoreError::Store(store_error) => match store_error {
            StoreError::InvalidInput { field, rule } => AppError::invalid_request(field, rule),
            other => AppError::new(CODE_INTERNAL, MESSAGE_INTERNAL)
                .with_detail("operation", "store")
                .with_detail("rule", store_rule(other)),
        },
        CoreError::Encode { section } => AppError::new(CODE_INTERNAL, MESSAGE_INTERNAL)
            .with_detail("operation", "encode_settings")
            .with_detail("section", *section),
        CoreError::Unavailable => AppError::internal("core_unavailable"),
        CoreError::Task { operation } => AppError::internal(operation),
        _ => AppError::internal("core"),
    }
}

fn store_rule(error: &StoreError) -> &'static str {
    match error {
        StoreError::Database { operation, .. }
        | StoreError::Io { operation }
        | StoreError::Unavailable { operation }
        | StoreError::Task { operation }
        | StoreError::Recovery { operation } => operation,
        StoreError::AlreadyExists { .. } => "already_exists",
        StoreError::NotFound { .. } => "not_found",
        StoreError::SchemaTooNew { .. } => "schema_too_new",
        StoreError::Migration { .. } => "migration",
        _ => "store",
    }
}

fn invalid(field: &str, rule: &str) -> AppError {
    AppError::invalid_request(field, rule)
}

/// Parses a lowercase hexadecimal info hash from an IPC argument.
pub fn parse_info_hash(raw: &str) -> Result<InfoHash, AppError> {
    raw.trim()
        .parse::<InfoHash>()
        .map_err(|_| invalid("info_hash", "invalid"))
}

/// Parses an optional folder string; blank strings clear the folder.
pub fn parse_optional_path(raw: Option<String>) -> Option<PathBuf> {
    let trimmed = raw?.trim().to_owned();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

/// Converts a source kind, text, and optional file bytes into a [`TorrentSource`].
pub fn parse_source(
    kind: &str,
    text: &str,
    file_bytes: Option<Vec<u8>>,
) -> Result<TorrentSource, AppError> {
    match kind {
        "file" => {
            let Some(bytes) = file_bytes else {
                return Err(invalid("file", "missing"));
            };
            if bytes.is_empty() {
                return Err(invalid("file", "empty"));
            }
            if bytes.len() > MAX_TORRENT_FILE_DTO_BYTES {
                return Err(invalid("file", "too_large"));
            }
            Ok(TorrentSource::TorrentFile(bytes))
        }
        "magnet" => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(invalid("source", "empty"));
            }
            let link = MagnetLink::parse(trimmed).map_err(|error| {
                AppError::new(CODE_INVALID_MAGNET, MESSAGE_INVALID_MAGNET)
                    .with_detail("rule", error.rule())
            })?;
            Ok(TorrentSource::Magnet(link))
        }
        "url" => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(invalid("source", "empty"));
            }
            Ok(TorrentSource::Url(trimmed.to_owned()))
        }
        _ => Err(invalid("source_kind", "invalid")),
    }
}

/// One row of the torrent list; progress, ratio, and ETA are computed in Rust.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TorrentDto {
    /// Canonical v1 info hash (lowercase hex).
    pub info_hash: String,
    /// Display name.
    pub name: String,
    /// Absolute output folder.
    pub output_folder: String,
    /// Zero-based position in the queue order.
    #[specta(type = specta_typescript::Number)]
    pub queue_position: u64,
    /// Lifecycle state token (`queued`, `checking`, `downloading`, `seeding`, `paused`, `failed`).
    pub state: String,
    /// Whether the torrent bypasses active-slot limits.
    pub force_start: bool,
    /// Selected bytes in the torrent.
    #[specta(type = specta_typescript::Number)]
    pub total_bytes: u64,
    /// Selected bytes verified or downloaded.
    #[specta(type = specta_typescript::Number)]
    pub progress_bytes: u64,
    /// Cumulative payload bytes downloaded over the torrent's lifetime.
    #[specta(type = specta_typescript::Number)]
    pub downloaded_bytes: u64,
    /// Cumulative bytes uploaded over the torrent's lifetime.
    #[specta(type = specta_typescript::Number)]
    pub uploaded_bytes: u64,
    /// Current download speed in bytes per second.
    #[specta(type = specta_typescript::Number)]
    pub download_speed_bps: u64,
    /// Current upload speed in bytes per second.
    #[specta(type = specta_typescript::Number)]
    pub upload_speed_bps: u64,
    /// Whether all selected data is verified on disk.
    pub finished: bool,
    /// Completion percentage in `[0, 100]`.
    pub progress: f64,
    /// Seed ratio (`uploaded / downloaded`), hundredths precision.
    pub ratio: f64,
    /// Estimated seconds remaining while downloading, or `null` when unknown.
    #[specta(type = Option<specta_typescript::Number>)]
    pub eta_seconds: Option<u64>,
    /// Effective seeding goal.
    pub seed_goal: SeedGoalDto,
    /// Whether the seeding goal has been reached and is stopping the torrent.
    pub seed_goal_reached: bool,
    /// Canonical labels attached to the torrent.
    pub labels: Vec<String>,
    /// Epoch milliseconds when the torrent was added.
    #[specta(type = specta_typescript::Number)]
    pub added_at_ms: u64,
    /// Per-torrent transfer limit override, or `null` when unlimited.
    pub rate_limits: Option<SpeedLimitsDto>,
}

/// One file entry inside a torrent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFileDto {
    /// Zero-based metadata index.
    pub index: u32,
    /// Relative on-disk path.
    pub path: String,
    /// File length in bytes.
    #[specta(type = specta_typescript::Number)]
    pub length: u64,
    /// Whether the file is selected for download.
    pub selected: bool,
    /// Priority tier token: `skip`, `low`, `normal`, or `high`.
    pub priority: String,
}

/// Metadata preview returned before a torrent is added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TorrentPreviewDto {
    /// Canonical v1 info hash (lowercase hex).
    pub info_hash: String,
    /// Display name.
    pub name: String,
    /// Resolved output folder.
    pub output_folder: String,
    /// Files in metadata order (all selected).
    pub files: Vec<TorrentFileDto>,
    /// Total size in bytes.
    #[specta(type = specta_typescript::Number)]
    pub total_bytes: u64,
    /// Merged, validated tracker URLs.
    pub trackers: Vec<String>,
}

/// Source of a preview request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRequest {
    /// `file`, `magnet`, or `url`.
    pub source_kind: String,
    /// Magnet link or HTTP(S) URL text; ignored for files.
    pub source: String,
    /// Raw `.torrent` bytes for `file` sources.
    pub file_bytes: Option<Vec<u8>>,
    /// Explicit output folder, or `null` for the engine default.
    pub output_folder: Option<String>,
    /// Additional tracker URLs merged into the preview.
    pub trackers: Vec<String>,
}

/// Request to add a torrent through the IPC boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AddTorrentRequestDto {
    /// `file`, `magnet`, or `url`.
    pub source_kind: String,
    /// Magnet link or HTTP(S) URL text; ignored for files.
    pub source: String,
    /// Raw `.torrent` bytes for `file` sources.
    pub file_bytes: Option<Vec<u8>>,
    /// Selected zero-based file indices; `null` selects every file.
    pub file_selection: Option<Vec<u32>>,
    /// Optional per-file priority tokens (`skip`, `low`, `normal`, `high`) in
    /// metadata order; conflicts with an explicit `fileSelection`.
    #[serde(default)]
    pub file_priorities: Option<Vec<String>>,
    /// Explicit output folder, or `null` for the engine default.
    pub output_folder: Option<String>,
    /// Additional tracker URLs.
    pub trackers: Vec<String>,
    /// When `true`, bypasses active-slot limits.
    pub force_start: bool,
}

/// Live peer row for the details pane.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PeerDto {
    /// Peer address (`ip:port`).
    pub address: String,
    /// Client name from the extended handshake, when known.
    pub client_name: Option<String>,
    /// Transport token (`tcp`, `utp`, `socks`), or `null` when unknown.
    pub connection: Option<String>,
    /// Lifecycle token (`queued`, `connecting`, `live`, `dead`, `not_needed`).
    pub state: String,
    /// Bytes downloaded from this peer.
    #[specta(type = specta_typescript::Number)]
    pub downloaded_bytes: u64,
    /// Bytes uploaded to this peer.
    #[specta(type = specta_typescript::Number)]
    pub uploaded_bytes: u64,
    /// Connection or protocol errors observed for this peer.
    pub errors: u32,
    /// Whether the peer connected to us (inbound).
    pub incoming: bool,
    /// Whether the peer advertises the complete torrent.
    pub seeder: bool,
    /// Number of pieces the peer advertises.
    pub pieces_have: u32,
    /// Total number of pieces in the torrent.
    pub pieces_total: u32,
    /// Whether we are choking this peer.
    pub am_choking: bool,
    /// Whether we are interested in this peer.
    pub am_interested: bool,
    /// Whether this peer is choking us.
    pub peer_choking: bool,
    /// Whether this peer is interested in us.
    pub peer_interested: bool,
    /// Current download rate from this peer in bytes per second.
    #[specta(type = specta_typescript::Number)]
    pub download_speed_bps: u64,
    /// Current upload rate to this peer in bytes per second.
    #[specta(type = specta_typescript::Number)]
    pub upload_speed_bps: u64,
}

/// One BEP 19 web seed of a torrent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WebSeedDto {
    /// Validated web seed base URL.
    pub url: String,
    /// State token: `idle`, `downloading`, `backing_off`, or `disabled`.
    pub state: String,
    /// Bytes received from this web seed and written to the torrent's files
    /// since the torrent was added in this process.
    #[specta(type = specta_typescript::Number)]
    pub downloaded_bytes: u64,
}

/// Piece have-map for the pieces view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PieceMapDto {
    /// Piece length in bytes.
    pub piece_length: u32,
    /// Total piece count.
    pub total_pieces: u32,
    /// Number of pieces present on disk.
    pub have_count: u32,
    /// One entry per piece: `1` present, `0` missing.
    pub pieces: Vec<u8>,
    /// One entry per piece: how many connected peers advertise it.
    pub availability: Vec<u32>,
}

/// One speed-history point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeedPointDto {
    /// Epoch milliseconds when the sample was recorded.
    #[specta(type = specta_typescript::Number)]
    pub at_ms: u64,
    /// Download speed in bytes per second.
    #[specta(type = specta_typescript::Number)]
    pub download_bps: u64,
    /// Upload speed in bytes per second.
    #[specta(type = specta_typescript::Number)]
    pub upload_bps: u64,
}

/// Aggregate session statistics and recent global speed history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GlobalStatsDto {
    /// Current aggregate download speed.
    #[specta(type = specta_typescript::Number)]
    pub download_bps: u64,
    /// Current aggregate upload speed.
    #[specta(type = specta_typescript::Number)]
    pub upload_bps: u64,
    /// Sum of selected progress bytes.
    #[specta(type = specta_typescript::Number)]
    pub downloaded_bytes: u64,
    /// Sum of uploaded bytes.
    #[specta(type = specta_typescript::Number)]
    pub uploaded_bytes: u64,
    /// Number of managed torrents.
    #[specta(type = specta_typescript::Number)]
    pub torrent_count: u64,
    /// Torrents currently downloading.
    #[specta(type = specta_typescript::Number)]
    pub downloading: u64,
    /// Torrents currently seeding.
    #[specta(type = specta_typescript::Number)]
    pub seeding: u64,
    /// Torrents currently paused.
    #[specta(type = specta_typescript::Number)]
    pub paused: u64,
    /// Torrents currently queued.
    #[specta(type = specta_typescript::Number)]
    pub queued: u64,
    /// Recent aggregate speed samples, oldest first.
    pub history: Vec<SpeedPointDto>,
}

/// Last known announce status of one tracker URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrackerStatusDto {
    /// Tracker URL as configured.
    pub url: String,
    /// State token: `disabled`, `announcing`, `working`, or `error`.
    pub state: String,
    /// Stable, sanitized explanation for disabled or error states.
    pub message: Option<String>,
    /// Epoch milliseconds when the state last changed.
    #[specta(type = specta_typescript::Number)]
    pub updated_at_ms: u64,
}

/// Combined details for the torrent details sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TorrentDetailsDto {
    /// Current list row for the torrent.
    pub torrent: TorrentDto,
    /// Files with current selection flags and priority tiers.
    pub files: Vec<TorrentFileDto>,
    /// Tracker URLs.
    pub trackers: Vec<String>,
    /// Last known announce status for each configured tracker.
    pub tracker_statuses: Vec<TrackerStatusDto>,
    /// Live peers at the time of the request.
    pub peers: Vec<PeerDto>,
    /// BEP 19 web seeds with their current state and delivered bytes.
    pub web_seeds: Vec<WebSeedDto>,
    /// Piece have-map.
    pub piece_map: PieceMapDto,
    /// Recent speed samples for this torrent.
    pub speed_history: Vec<SpeedPointDto>,
}

/// Seeding goal DTO.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SeedGoalDto {
    /// Target ratio (for example `1.5`), or `null` when no ratio goal is set.
    pub ratio: Option<f64>,
    /// Target seeded minutes, or `null` when no time goal is set.
    pub time_minutes: Option<u32>,
    /// Action when the goal is reached: `pause` or `remove`.
    pub action: String,
}

/// Transfer limits DTO; zero means unlimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeedLimitsDto {
    /// Download limit in bytes per second; zero is unlimited.
    #[specta(type = specta_typescript::Number)]
    pub download_bps: u64,
    /// Upload limit in bytes per second; zero is unlimited.
    #[specta(type = specta_typescript::Number)]
    pub upload_bps: u64,
}

/// Active-slot queue limits DTO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QueueLimitsDto {
    /// Maximum non-forced active downloads.
    pub max_active_downloads: u32,
    /// Maximum non-forced active seeds.
    pub max_active_seeds: u32,
}

/// Weekly alternate-speed schedule DTO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeedScheduleDto {
    /// Whether the schedule is active.
    pub enabled: bool,
    /// Bitmask of days, Monday = bit 0 through Sunday = bit 6.
    pub days: u8,
    /// Window start in minutes since local midnight.
    pub start_minute: u16,
    /// Window end in minutes since local midnight.
    pub end_minute: u16,
}

/// Normal limits, alternate limits, and schedule DTO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeedSettingsDto {
    /// Limits outside alternate windows.
    pub normal: SpeedLimitsDto,
    /// Limits inside alternate windows.
    pub alternate: SpeedLimitsDto,
    /// Weekly schedule.
    pub schedule: SpeedScheduleDto,
}

/// Program to run on completion DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProgramActionDto {
    /// Executable path or name.
    pub program: String,
    /// Argument vector.
    pub args: Vec<String>,
}

/// Completion actions DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CompletionActionsDto {
    /// Request a desktop notification.
    pub notify: bool,
    /// Request opening the output folder.
    pub open_folder: bool,
    /// Optional program to launch.
    pub run_program: Option<ProgramActionDto>,
}

/// Network, BitTorrent, proxy, and interface binding settings DTO.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSettingsDto {
    /// Fixed listen port (`1..=65535`), or `null` for an ephemeral port.
    ///
    /// Stored as `u32` on the wire so out-of-range ports reach validation and
    /// return a typed inline error instead of failing deserialization.
    pub listen_port: Option<u32>,
    /// `tcpAndUtp` or `tcpOnly`.
    pub listen_mode: String,
    /// Whether DHT is enabled (forced off while a proxy is configured).
    pub enable_dht: bool,
    /// Whether tracker announces are enabled.
    pub enable_trackers: bool,
    /// Whether local service discovery is enabled.
    pub enable_local_discovery: bool,
    /// Whether UPnP port forwarding is requested.
    pub enable_upnp: bool,
    /// SOCKS5 proxy URL without credentials, or `null`.
    pub proxy_url: Option<String>,
    /// Network interface name (Linux, macOS, or Windows), or `null`.
    pub bind_device_name: Option<String>,
    /// Pause all traffic while the bound interface is not operational.
    pub kill_switch: bool,
}

/// Download path settings DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PathsSettingsDto {
    /// Default download root, or `null` for the platform default.
    pub download_root: Option<String>,
}

/// Desktop appearance preferences DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UiSettingsDto {
    /// `light`, `dark`, or `amoled`.
    pub theme: String,
    /// `comfortable` or `compact`.
    pub density: String,
    /// `ltr` or `rtl`.
    pub direction: String,
}

/// Advanced engine settings DTO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AdvancedSettingsDto {
    /// Maximum concurrent pending incoming handshake checks.
    pub max_pending_incoming_handshake_checks: u32,
}

/// Watch-folder settings DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WatchSettingsDto {
    /// Whether the watch folder is active.
    pub enabled: bool,
    /// Watched folder path, or `null`.
    pub folder: Option<String>,
    /// Output folder for added torrents, or `null` for the default.
    pub output_folder: Option<String>,
}

/// Complete settings DTO returned by every settings command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDto {
    /// Queue limits.
    pub queue: QueueLimitsDto,
    /// Speed limits and schedule.
    pub speed: SpeedSettingsDto,
    /// Default seeding goal.
    pub seeding: SeedGoalDto,
    /// Completion actions.
    pub completion: CompletionActionsDto,
    /// Network and proxy settings.
    pub network: NetworkSettingsDto,
    /// Download path settings.
    pub paths: PathsSettingsDto,
    /// Desktop appearance preferences.
    pub ui: UiSettingsDto,
    /// Advanced engine settings.
    pub advanced: AdvancedSettingsDto,
    /// Watch-folder settings.
    pub watch: WatchSettingsDto,
    /// Search provider settings (never contains API keys).
    pub search: SearchSettingsDto,
    /// Desktop shell integration preferences.
    pub desktop: DesktopSettingsDto,
    /// Application update preferences.
    pub update: UpdateSettingsDto,
    /// Mobile transfer restriction preferences.
    pub mobile: MobileSettingsDto,
}

/// Label with its usage count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LabelDto {
    /// Canonical label name.
    pub name: String,
    /// Number of torrents carrying this label.
    #[specta(type = specta_typescript::Number)]
    pub count: u64,
}

/// Request to create a `.torrent` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CreateTorrentRequestDto {
    /// Absolute path of the file or folder to include.
    pub path: String,
    /// Optional display name override.
    pub name: Option<String>,
    /// Tracker URLs written into the torrent.
    pub trackers: Vec<String>,
    /// Explicit piece length in bytes, or `null` for the default (2 MiB).
    pub piece_length: Option<u32>,
    /// Absolute path of the `.torrent` file to write.
    pub output_path: String,
    /// When `true`, mark the torrent as private (BEP 27).
    #[serde(default)]
    pub private: bool,
}

/// Result of creating a `.torrent` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CreatedTorrentDto {
    /// Canonical v1 info hash (lowercase hex).
    pub info_hash: String,
    /// Canonical display name.
    pub name: String,
    /// Total bytes included.
    #[specta(type = specta_typescript::Number)]
    pub total_bytes: u64,
    /// Number of files included.
    pub file_count: u32,
    /// Absolute path the `.torrent` file was written to.
    pub output_path: String,
    /// Serialized `.torrent` bytes, ready to seed through `torrent_add`.
    pub bytes: Vec<u8>,
    /// Magnet URI carrying the info hash and trackers.
    pub magnet: String,
}

/// Initial snapshot sent on the core stream channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoreSnapshotDto {
    /// Every managed torrent in queue order.
    pub torrents: Vec<TorrentDto>,
}

/// Incremental list update: full rows for changed torrents and hashes removed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoreDeltaDto {
    /// Rows added or changed, in queue order.
    pub upserted: Vec<TorrentDto>,
    /// Info hashes removed from the list.
    pub removed: Vec<String>,
}

/// Payload of an [`crate::EventEnvelope`] on the core stream channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreStreamEvent {
    /// First message on a channel; replaces the list.
    Snapshot {
        /// Complete list state.
        snapshot: CoreSnapshotDto,
    },
    /// Subsequent message; applies upserts and removals by info hash.
    Delta {
        /// Incremental list change.
        delta: CoreDeltaDto,
    },
}

/// Applies a core state and statistics sample to an existing wire row.
///
/// Structural fields (name, queue position, labels, seeding goal, and rate
/// limits) are left untouched so incremental stream updates do not rebuild
/// fields that only change on an explicit mutation.
#[allow(clippy::cast_precision_loss)]
pub fn apply_torrent_stats(dto: &mut TorrentDto, state: TorrentState, sample: &TorrentStats) {
    let total = sample.total_bytes.get();
    let progress_bytes = sample.progress_bytes.get();
    let progress = if total == 0 {
        0.0
    } else {
        (progress_bytes as f64 / total as f64) * 100.0
    };
    let ratio = f64::from(sample.ratio().hundredths()) / 100.0;
    let download_speed = sample.download_speed_bps.get();
    let eta_seconds = if state == TorrentState::Downloading && download_speed > 0 {
        Some(
            total
                .saturating_sub(progress_bytes)
                .div_ceil(download_speed),
        )
    } else {
        None
    };
    let state_token = state.as_str();
    if dto.state != state_token {
        dto.state.clear();
        dto.state.push_str(state_token);
    }
    dto.total_bytes = total;
    dto.progress_bytes = progress_bytes;
    dto.downloaded_bytes = sample.downloaded_bytes.get();
    dto.uploaded_bytes = sample.uploaded_bytes.get();
    dto.download_speed_bps = download_speed;
    dto.upload_speed_bps = sample.upload_speed_bps.get();
    dto.finished = sample.finished;
    dto.progress = progress;
    dto.ratio = ratio;
    dto.eta_seconds = eta_seconds;
}

/// Converts a core snapshot into its wire DTO.
#[must_use]
pub fn torrent_dto(snapshot: &TorrentSnapshot) -> TorrentDto {
    let mut dto = TorrentDto {
        info_hash: snapshot.info_hash.to_hex(),
        name: snapshot.name.clone(),
        output_folder: snapshot.output_folder.to_string_lossy().into_owned(),
        queue_position: snapshot.queue_position,
        state: String::new(),
        force_start: snapshot.force_start,
        total_bytes: 0,
        progress_bytes: 0,
        downloaded_bytes: 0,
        uploaded_bytes: 0,
        download_speed_bps: 0,
        upload_speed_bps: 0,
        finished: false,
        progress: 0.0,
        ratio: 0.0,
        eta_seconds: None,
        seed_goal: seed_goal_to_dto(&snapshot.seed_goal),
        seed_goal_reached: snapshot.seed_goal_reached,
        labels: snapshot.labels.clone(),
        added_at_ms: snapshot.added_at_ms,
        rate_limits: snapshot
            .rate_limits
            .map(|limits| speed_limits_to_dto(&limits)),
    };
    apply_torrent_stats(&mut dto, snapshot.state, &snapshot.stats);
    dto
}

/// Converts an engine file entry into its wire DTO.
#[must_use]
pub fn file_to_dto(file: &EngineTorrentFile) -> TorrentFileDto {
    TorrentFileDto {
        index: u32::try_from(file.index.as_usize()).unwrap_or(u32::MAX),
        path: file.path.as_str().to_owned(),
        length: file.length.get(),
        selected: file.selected,
        priority: file_priority_to_token(file.priority).to_owned(),
    }
}

/// Maps a priority tier to its wire token.
#[must_use]
pub fn file_priority_to_token(priority: FilePriority) -> &'static str {
    match priority {
        FilePriority::Skip => "skip",
        FilePriority::Low => "low",
        FilePriority::Normal => "normal",
        FilePriority::High => "high",
    }
}

/// Parses a priority tier token.
pub fn file_priority_from_token(token: &str) -> Result<FilePriority, AppError> {
    match token.trim() {
        "skip" => Ok(FilePriority::Skip),
        "low" => Ok(FilePriority::Low),
        "normal" => Ok(FilePriority::Normal),
        "high" => Ok(FilePriority::High),
        _ => Err(invalid("file_priorities", "invalid")),
    }
}

/// Parses a list of priority tokens, rejecting unknown tokens.
pub fn file_priorities_from_tokens(tokens: &[String]) -> Result<Vec<FilePriority>, AppError> {
    tokens
        .iter()
        .map(|token| file_priority_from_token(token))
        .collect()
}

/// Converts a metadata preview into its wire DTO.
#[must_use]
pub fn preview_to_dto(preview: &TorrentPreview) -> TorrentPreviewDto {
    TorrentPreviewDto {
        info_hash: preview.info_hash.to_hex(),
        name: preview.name.clone(),
        output_folder: preview.output_folder.to_string_lossy().into_owned(),
        files: preview.files.iter().map(file_to_dto).collect(),
        total_bytes: preview.total_bytes.get(),
        trackers: preview.trackers.clone(),
    }
}

/// Converts a created torrent into its wire DTO.
#[must_use]
pub fn created_to_dto(created: &CreatedTorrent) -> CreatedTorrentDto {
    CreatedTorrentDto {
        info_hash: created.info_hash.to_hex(),
        name: created.name.clone(),
        total_bytes: created.total_bytes.get(),
        file_count: u32::try_from(created.file_count).unwrap_or(u32::MAX),
        output_path: created.output_path.to_string_lossy().into_owned(),
        bytes: created.bytes.clone(),
        magnet: created.magnet.clone(),
    }
}

/// Converts a peer snapshot into its wire DTO.
#[must_use]
pub fn peer_to_dto(peer: &PeerSnapshot) -> PeerDto {
    let connection = peer.connection.map(|kind| match kind {
        PeerConnectionKind::Tcp => "tcp",
        PeerConnectionKind::Utp => "utp",
        PeerConnectionKind::Socks => "socks",
        _ => "unknown",
    });
    let state = match peer.state {
        PeerState::Queued => "queued",
        PeerState::Connecting => "connecting",
        PeerState::Live => "live",
        PeerState::Dead => "dead",
        PeerState::NotNeeded => "not_needed",
        _ => "unknown",
    };
    PeerDto {
        address: peer.address.clone(),
        client_name: peer.client_name.clone(),
        connection: connection.map(str::to_owned),
        state: state.to_owned(),
        downloaded_bytes: peer.downloaded_bytes.get(),
        uploaded_bytes: peer.uploaded_bytes.get(),
        errors: peer.errors,
        incoming: peer.incoming,
        seeder: peer.seeder,
        pieces_have: peer.pieces_have,
        pieces_total: peer.pieces_total,
        am_choking: peer.am_choking,
        am_interested: peer.am_interested,
        peer_choking: peer.peer_choking,
        peer_interested: peer.peer_interested,
        download_speed_bps: peer.download_speed_bps.get(),
        upload_speed_bps: peer.upload_speed_bps.get(),
    }
}

/// Converts a tracker status snapshot into its wire DTO.
#[must_use]
pub fn tracker_status_to_dto(status: &TrackerStatusSnapshot) -> TrackerStatusDto {
    let state = match status.state {
        TrackerAnnounceState::Disabled => "disabled",
        TrackerAnnounceState::Announcing => "announcing",
        TrackerAnnounceState::Working => "working",
        _ => "error",
    };
    TrackerStatusDto {
        url: status.url.clone(),
        state: state.to_owned(),
        message: status.message.clone(),
        updated_at_ms: status.updated_at_ms,
    }
}

/// Converts a web seed snapshot into its wire DTO.
#[must_use]
pub fn web_seed_to_dto(seed: &WebSeedSnapshot) -> WebSeedDto {
    let state = match seed.state {
        WebSeedState::Idle => "idle",
        WebSeedState::Downloading => "downloading",
        WebSeedState::BackingOff => "backing_off",
        WebSeedState::Disabled => "disabled",
        _ => "unknown",
    };
    WebSeedDto {
        url: seed.url.clone(),
        state: state.to_owned(),
        downloaded_bytes: seed.downloaded_bytes.get(),
    }
}

/// Converts a piece map into its wire DTO.
#[must_use]
pub fn piece_map_to_dto(map: &PieceMap) -> PieceMapDto {
    PieceMapDto {
        piece_length: map.piece_length,
        total_pieces: map.total_pieces,
        have_count: map.have_count(),
        pieces: map.pieces.clone(),
        availability: map.availability.clone(),
    }
}

/// Converts a speed sample into its wire DTO.
#[must_use]
pub fn speed_point_to_dto(sample: &SpeedSample) -> SpeedPointDto {
    SpeedPointDto {
        at_ms: sample.at_ms,
        download_bps: sample.download_bps.get(),
        upload_bps: sample.upload_bps.get(),
    }
}

/// Converts aggregate session statistics into their wire DTO.
#[must_use]
pub fn global_stats_to_dto(stats: &GlobalStats) -> GlobalStatsDto {
    GlobalStatsDto {
        download_bps: stats.download_bps.get(),
        upload_bps: stats.upload_bps.get(),
        downloaded_bytes: stats.downloaded_bytes.get(),
        uploaded_bytes: stats.uploaded_bytes.get(),
        torrent_count: stats.torrent_count,
        downloading: stats.downloading,
        seeding: stats.seeding,
        paused: stats.paused,
        queued: stats.queued,
        history: stats.history.iter().map(speed_point_to_dto).collect(),
    }
}

/// Converts a label summary into its wire DTO.
#[must_use]
pub fn label_to_dto(summary: &LabelSummary) -> LabelDto {
    LabelDto {
        name: summary.name.clone(),
        count: summary.torrent_count,
    }
}

fn speed_limits_to_dto(limits: &SpeedLimits) -> SpeedLimitsDto {
    SpeedLimitsDto {
        download_bps: limits.download_bps.get(),
        upload_bps: limits.upload_bps.get(),
    }
}

fn speed_limits_from_dto(dto: SpeedLimitsDto) -> SpeedLimits {
    SpeedLimits::new(
        swarm_domain::Rate::new(dto.download_bps),
        swarm_domain::Rate::new(dto.upload_bps),
    )
}

fn seed_goal_to_dto(goal: &SeedGoal) -> SeedGoalDto {
    SeedGoalDto {
        ratio: goal
            .ratio
            .map(|ratio| f64::from(ratio.hundredths()) / 100.0),
        time_minutes: goal.time_minutes,
        action: goal_action_to_token(goal.action).to_owned(),
    }
}

fn goal_action_to_token(action: SeedGoalAction) -> &'static str {
    match action {
        SeedGoalAction::Remove => "remove",
        // `SeedGoalAction` is non-exhaustive and `Pause` is its default.
        _ => "pause",
    }
}

/// Parses a seeding goal DTO, validating ratio precision and action tokens.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn seed_goal_from_dto(dto: &SeedGoalDto) -> Result<SeedGoal, AppError> {
    let ratio = match dto.ratio {
        None => None,
        Some(value) => {
            if !value.is_finite() || value <= 0.0 {
                return Err(invalid("ratio", "zero"));
            }
            let scaled = (value * 100.0).round();
            if scaled > f64::from(RATIO_MAX_HUNDREDTHS) {
                return Err(invalid("ratio", "out_of_range"));
            }
            let hundredths = scaled as u32;
            let ratio =
                Ratio::from_hundredths(hundredths).map_err(|_| invalid("ratio", "out_of_range"))?;
            Some(ratio)
        }
    };
    let action = match dto.action.as_str() {
        "pause" => SeedGoalAction::Pause,
        "remove" => SeedGoalAction::Remove,
        _ => return Err(invalid("action", "invalid")),
    };
    let goal = SeedGoal {
        ratio,
        time_minutes: dto.time_minutes,
        action,
    };
    goal.validate().map_err(|error| core_error(&error))?;
    Ok(goal)
}

/// Converts a queue limits DTO into core queue limits.
pub fn queue_limits_from_dto(dto: QueueLimitsDto) -> QueueLimits {
    QueueLimits::new(
        usize::try_from(dto.max_active_downloads).unwrap_or(usize::MAX),
        usize::try_from(dto.max_active_seeds).unwrap_or(usize::MAX),
    )
}

/// Converts a speed settings DTO into core speed settings.
pub fn speed_settings_from_dto(dto: SpeedSettingsDto) -> Result<SpeedSettings, AppError> {
    let days = DaySet::from_bits(dto.schedule.days).map_err(|error| core_error(&error))?;
    Ok(SpeedSettings {
        normal: speed_limits_from_dto(dto.normal),
        alternate: speed_limits_from_dto(dto.alternate),
        schedule: SpeedSchedule {
            enabled: dto.schedule.enabled,
            days,
            start_minute: dto.schedule.start_minute,
            end_minute: dto.schedule.end_minute,
        },
    })
}

/// Converts a completion actions DTO into core completion actions.
pub fn completion_from_dto(dto: CompletionActionsDto) -> CompletionActions {
    CompletionActions {
        notify: dto.notify,
        open_folder: dto.open_folder,
        run_program: dto.run_program.map(|program| ProgramAction {
            program: program.program,
            args: program.args,
        }),
    }
}

/// Parses network settings, validating enum tokens and trimming optional text.
pub fn network_from_dto(dto: NetworkSettingsDto) -> Result<NetworkSettings, AppError> {
    let listen_mode = match dto.listen_mode.as_str() {
        "tcpAndUtp" => ListenModeSetting::TcpAndUtp,
        "tcpOnly" => ListenModeSetting::TcpOnly,
        _ => return Err(invalid("listen_mode", "invalid")),
    };
    let listen_port = match dto.listen_port {
        None => None,
        Some(0) => return Err(invalid("listen_port", "zero")),
        Some(port) => {
            Some(u16::try_from(port).map_err(|_| invalid("listen_port", "out_of_range"))?)
        }
    };
    Ok(NetworkSettings {
        listen_port,
        listen_mode,
        enable_dht: dto.enable_dht,
        enable_trackers: dto.enable_trackers,
        enable_local_discovery: dto.enable_local_discovery,
        enable_upnp: dto.enable_upnp,
        proxy_url: dto
            .proxy_url
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        bind_device_name: dto
            .bind_device_name
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        kill_switch: dto.kill_switch,
    })
}

/// Parses path settings from their DTO.
pub fn paths_from_dto(dto: PathsSettingsDto) -> PathsSettings {
    PathsSettings {
        download_root: parse_optional_path(dto.download_root),
    }
}

/// Parses UI appearance preferences from their DTO.
pub fn ui_from_dto(dto: &UiSettingsDto) -> Result<UiSettings, AppError> {
    let theme = match dto.theme.as_str() {
        "light" => swarm_core::UiTheme::Light,
        "dark" => swarm_core::UiTheme::Dark,
        "amoled" => swarm_core::UiTheme::Amoled,
        _ => return Err(invalid("theme", "invalid")),
    };
    let density = match dto.density.as_str() {
        "comfortable" => swarm_core::UiDensity::Comfortable,
        "compact" => swarm_core::UiDensity::Compact,
        _ => return Err(invalid("density", "invalid")),
    };
    let direction = match dto.direction.as_str() {
        "ltr" => swarm_core::UiDirection::Ltr,
        "rtl" => swarm_core::UiDirection::Rtl,
        _ => return Err(invalid("direction", "invalid")),
    };
    Ok(UiSettings {
        theme,
        density,
        direction,
    })
}

/// Parses advanced settings from their DTO.
pub fn advanced_from_dto(dto: AdvancedSettingsDto) -> AdvancedSettings {
    AdvancedSettings {
        max_pending_incoming_handshake_checks: usize::try_from(
            dto.max_pending_incoming_handshake_checks,
        )
        .unwrap_or(usize::MAX),
    }
}

/// Parses watch-folder settings from their DTO.
pub fn watch_from_dto(dto: WatchSettingsDto) -> WatchSettings {
    WatchSettings {
        enabled: dto.enabled,
        folder: parse_optional_path(dto.folder),
        output_folder: parse_optional_path(dto.output_folder),
    }
}

/// Converts an add-torrent DTO into a core [`AddTorrentRequest`].
pub fn add_request_from_dto(dto: AddTorrentRequestDto) -> Result<AddTorrentRequest, AppError> {
    let source = parse_source(&dto.source_kind, &dto.source, dto.file_bytes)?;
    let file_selection = match dto.file_selection {
        None => FileSelection::All,
        Some(indices) => FileSelection::Selected(
            indices
                .into_iter()
                .map(swarm_domain::FileIndex::new)
                .collect(),
        ),
    };
    let file_priorities = match dto.file_priorities {
        None => None,
        Some(tokens) => Some(file_priorities_from_tokens(&tokens)?),
    };
    Ok(AddTorrentRequest {
        source,
        file_selection,
        file_priorities,
        output_folder: parse_optional_path(dto.output_folder),
        trackers: dto.trackers,
        force_start: dto.force_start,
    })
}

/// Converts a create-torrent DTO into the engine request.
pub fn create_request_from_dto(dto: CreateTorrentRequestDto) -> CreateTorrentRequest {
    CreateTorrentRequest {
        path: PathBuf::from(dto.path.trim()),
        name: dto
            .name
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        trackers: dto.trackers,
        piece_length: dto.piece_length,
        output_path: PathBuf::from(dto.output_path.trim()),
        private: dto.private,
    }
}

/// Converts complete settings into the combined wire DTO.
#[must_use]
pub fn settings_to_dto(settings: &AppSettings) -> SettingsDto {
    let path_string = |path: &Option<PathBuf>| {
        path.as_ref()
            .and_then(|value| value.to_str())
            .map(str::to_owned)
    };
    SettingsDto {
        queue: QueueLimitsDto {
            max_active_downloads: u32::try_from(settings.queue.max_active_downloads)
                .unwrap_or(u32::MAX),
            max_active_seeds: u32::try_from(settings.queue.max_active_seeds).unwrap_or(u32::MAX),
        },
        speed: SpeedSettingsDto {
            normal: speed_limits_to_dto(&settings.speed.normal),
            alternate: speed_limits_to_dto(&settings.speed.alternate),
            schedule: SpeedScheduleDto {
                enabled: settings.speed.schedule.enabled,
                days: settings.speed.schedule.days.bits(),
                start_minute: settings.speed.schedule.start_minute,
                end_minute: settings.speed.schedule.end_minute,
            },
        },
        seeding: seed_goal_to_dto(&settings.seeding),
        completion: CompletionActionsDto {
            notify: settings.completion.notify,
            open_folder: settings.completion.open_folder,
            run_program: settings
                .completion
                .run_program
                .as_ref()
                .map(|program| ProgramActionDto {
                    program: program.program.clone(),
                    args: program.args.clone(),
                }),
        },
        network: NetworkSettingsDto {
            listen_port: settings.network.listen_port.map(u32::from),
            listen_mode: match settings.network.listen_mode {
                ListenModeSetting::TcpAndUtp => "tcpAndUtp",
                ListenModeSetting::TcpOnly => "tcpOnly",
            }
            .to_owned(),
            enable_dht: settings.network.enable_dht,
            enable_trackers: settings.network.enable_trackers,
            enable_local_discovery: settings.network.enable_local_discovery,
            enable_upnp: settings.network.enable_upnp,
            proxy_url: settings.network.proxy_url.clone(),
            bind_device_name: settings.network.bind_device_name.clone(),
            kill_switch: settings.network.kill_switch,
        },
        paths: PathsSettingsDto {
            download_root: path_string(&settings.paths.download_root),
        },
        ui: UiSettingsDto {
            theme: match settings.ui.theme {
                swarm_core::UiTheme::Light => "light",
                swarm_core::UiTheme::Dark => "dark",
                swarm_core::UiTheme::Amoled => "amoled",
            }
            .to_owned(),
            density: match settings.ui.density {
                swarm_core::UiDensity::Comfortable => "comfortable",
                swarm_core::UiDensity::Compact => "compact",
            }
            .to_owned(),
            direction: match settings.ui.direction {
                swarm_core::UiDirection::Ltr => "ltr",
                swarm_core::UiDirection::Rtl => "rtl",
            }
            .to_owned(),
        },
        advanced: AdvancedSettingsDto {
            max_pending_incoming_handshake_checks: u32::try_from(
                settings.advanced.max_pending_incoming_handshake_checks,
            )
            .unwrap_or(u32::MAX),
        },
        watch: WatchSettingsDto {
            enabled: settings.watch.enabled,
            folder: path_string(&settings.watch.folder),
            output_folder: path_string(&settings.watch.output_folder),
        },
        search: search_settings_to_dto(&settings.search),
        desktop: desktop_to_dto(&settings.desktop),
        update: update_settings_to_dto(&settings.update),
        mobile: mobile_settings_to_dto(&settings.mobile),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swarm_core::TorrentSnapshot;
    use swarm_domain::{Bytes, Rate};
    use swarm_engine::TorrentStats;

    fn snapshot(
        state: TorrentState,
        total: u64,
        progress: u64,
        downloaded: u64,
        uploaded: u64,
    ) -> TorrentSnapshot {
        TorrentSnapshot {
            info_hash: InfoHash::from_bytes([7; 20]),
            name: "sample".to_owned(),
            output_folder: PathBuf::from("/downloads/sample"),
            queue_position: 2,
            state,
            stats: TorrentStats {
                state,
                total_bytes: Bytes::new(total),
                progress_bytes: Bytes::new(progress),
                downloaded_bytes: Bytes::new(downloaded),
                uploaded_bytes: Bytes::new(uploaded),
                download_speed_bps: Rate::new(1_000),
                upload_speed_bps: Rate::new(50),
                finished: false,
            },
            force_start: false,
            seed_goal: SeedGoal::pause_at_ratio(Ratio::from_hundredths(150).unwrap_or(Ratio::ONE)),
            seed_goal_reached: false,
            labels: vec!["Linux".to_owned()],
            added_at_ms: 1_700_000_000_000,
            rate_limits: None,
        }
    }

    #[test]
    fn web_seed_dto_maps_state_tokens_and_bytes() {
        let cases = [
            (WebSeedState::Idle, "idle"),
            (WebSeedState::Downloading, "downloading"),
            (WebSeedState::BackingOff, "backing_off"),
            (WebSeedState::Disabled, "disabled"),
        ];
        for (state, token) in cases {
            let dto = web_seed_to_dto(&WebSeedSnapshot {
                url: "https://archive.org/download/".to_owned(),
                state,
                downloaded_bytes: Bytes::new(2_048),
            });
            assert_eq!(dto.url, "https://archive.org/download/");
            assert_eq!(dto.state, token);
            assert_eq!(dto.downloaded_bytes, 2_048);
        }
    }

    #[test]
    fn torrent_dto_computes_progress_ratio_and_eta() {
        let dto = torrent_dto(&snapshot(
            TorrentState::Downloading,
            4_000,
            1_000,
            1_000,
            500,
        ));
        assert_eq!(dto.progress, 25.0);
        assert_eq!(dto.ratio, 0.5);
        assert_eq!(dto.downloaded_bytes, 1_000);
        assert_eq!(dto.eta_seconds, Some(3));
        assert_eq!(dto.seed_goal.ratio, Some(1.5));
        assert_eq!(dto.seed_goal.action, "pause");
        let paused = torrent_dto(&snapshot(TorrentState::Paused, 4_000, 1_000, 4_000, 500));
        assert_eq!(paused.eta_seconds, None);
    }

    #[test]
    fn apply_torrent_stats_matches_a_full_snapshot_conversion() {
        let mut dto = torrent_dto(&snapshot(TorrentState::Queued, 8_000, 0, 0, 0));
        let next = snapshot(TorrentState::Seeding, 4_000, 4_000, 2_000, 3_000);
        apply_torrent_stats(&mut dto, next.state, &next.stats);
        assert_eq!(dto, torrent_dto(&next));
        assert_eq!(dto.state, "seeding");
        assert_eq!(dto.progress, 100.0);
        assert_eq!(dto.ratio, 1.5);
        assert_eq!(dto.eta_seconds, None);
    }

    #[test]
    fn seed_goal_validation_rejects_bad_inputs() {
        let ok = seed_goal_from_dto(&SeedGoalDto {
            ratio: Some(1.25),
            time_minutes: Some(30),
            action: "remove".to_owned(),
        });
        assert!(ok.is_ok());
        for dto in [
            SeedGoalDto {
                ratio: Some(0.0),
                time_minutes: None,
                action: "pause".into(),
            },
            SeedGoalDto {
                ratio: Some(f64::NAN),
                time_minutes: None,
                action: "pause".into(),
            },
            SeedGoalDto {
                ratio: None,
                time_minutes: None,
                action: "explode".into(),
            },
            SeedGoalDto {
                ratio: None,
                time_minutes: Some(0),
                action: "pause".into(),
            },
        ] {
            assert!(seed_goal_from_dto(&dto).is_err());
        }
    }

    #[test]
    fn network_dto_rejects_zero_and_overflowing_ports_as_typed_errors() {
        let base = NetworkSettingsDto {
            listen_port: None,
            listen_mode: "tcpAndUtp".to_owned(),
            enable_dht: true,
            enable_trackers: true,
            enable_local_discovery: true,
            enable_upnp: false,
            proxy_url: None,
            bind_device_name: None,
            kill_switch: false,
        };
        let zero = network_from_dto(NetworkSettingsDto {
            listen_port: Some(0),
            ..base.clone()
        })
        .expect_err("zero port");
        assert_eq!(
            zero.details.get("field").map(String::as_str),
            Some("listen_port")
        );
        assert_eq!(zero.details.get("rule").map(String::as_str), Some("zero"));
        let overflow = network_from_dto(NetworkSettingsDto {
            listen_port: Some(70_000),
            ..base.clone()
        })
        .expect_err("overflowing port");
        assert_eq!(
            overflow.details.get("rule").map(String::as_str),
            Some("out_of_range")
        );
        let valid = network_from_dto(NetworkSettingsDto {
            listen_port: Some(6_881),
            ..base
        })
        .expect("valid port");
        assert_eq!(valid.listen_port, Some(6_881));
    }

    #[test]
    fn parse_source_validates_kinds_and_magnets() {
        assert!(parse_source("file", "", None).is_err());
        assert!(parse_source("file", "", Some(Vec::new())).is_err());
        assert!(parse_source("file", "", Some(vec![1, 2, 3])).is_ok());
        assert!(parse_source("magnet", "not-a-magnet", None).is_err());
        let magnet = format!("magnet:?xt=urn:btih:{}", "ab".repeat(20));
        assert!(parse_source("magnet", &magnet, None).is_ok());
        assert!(parse_source("url", "  ", None).is_err());
        assert!(parse_source("ftp", "x", None).is_err());
    }

    #[test]
    fn settings_dto_includes_desktop_preferences() {
        let settings = AppSettings {
            desktop: swarm_core::DesktopSettings {
                start_on_login: true,
                hide_to_tray_on_close: true,
            },
            ..AppSettings::default()
        };
        let dto = settings_to_dto(&settings);
        assert!(dto.desktop.start_on_login);
        assert!(dto.desktop.hide_to_tray_on_close);
        let json = serde_json::to_value(&dto).expect("serialize settings dto");
        let desktop = json.get("desktop");
        assert_eq!(
            desktop
                .and_then(|value| value.get("startOnLogin"))
                .and_then(serde_json::Value::as_bool),
            Some(true)
        );
        assert_eq!(
            desktop
                .and_then(|value| value.get("hideToTrayOnClose"))
                .and_then(serde_json::Value::as_bool),
            Some(true)
        );
    }

    #[test]
    fn settings_dto_includes_mobile_preferences() {
        let settings = AppSettings {
            mobile: swarm_core::MobileSettings {
                wifi_only: true,
                battery_aware: true,
            },
            ..AppSettings::default()
        };
        let dto = settings_to_dto(&settings);
        assert!(dto.mobile.wifi_only);
        assert!(dto.mobile.battery_aware);
        let json = serde_json::to_value(&dto).expect("serialize settings dto");
        assert_eq!(
            json.get("mobile")
                .and_then(|value| value.get("wifiOnly"))
                .and_then(serde_json::Value::as_bool),
            Some(true)
        );
        assert_eq!(
            json.get("mobile")
                .and_then(|value| value.get("batteryAware"))
                .and_then(serde_json::Value::as_bool),
            Some(true)
        );
    }

    #[test]
    fn core_errors_map_to_stable_envelopes() {
        let error = CoreError::InvalidInput {
            field: "ratio",
            rule: "zero",
        };
        let mapped = core_error(&error);
        assert_eq!(mapped.code, "invalid_request");
        assert_eq!(
            mapped.details.get("field").map(String::as_str),
            Some("ratio")
        );
        let missing = CoreError::TorrentNotFound {
            info_hash: InfoHash::from_bytes([1; 20]),
        };
        assert_eq!(core_error(&missing).code, CODE_TORRENT_NOT_FOUND);
    }
}
