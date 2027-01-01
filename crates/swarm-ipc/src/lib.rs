//! Swarm's IPC contract: the wire types shared by the Rust core and the UI.
//!
//! Rust is the single source of truth (`TASK.md` D9). The TypeScript bindings in
//! `apps/app/ui/src/lib/ipc/bindings.ts` are generated from these types and
//! from the `#[tauri::command]` signatures in `apps/app/src-tauri/src/ipc.rs`
//! by `tauri-specta`; `just bindings-check` fails when they are stale.
//!
//! The contract has four parts, documented in `docs/architecture.md` §4 and
//! ADR-0007:
//!
//! 1. **Error envelope** - every fallible command returns `Result<T, AppError>`;
//!    [`AppError`] is `{ code, message_key, details }` on the wire.
//! 2. **Event envelope** - streaming commands take a
//!    `tauri::ipc::Channel<EventEnvelope<Event>>`; [`EventEnvelope`] carries
//!    `{ protocol_version, seq, emitted_at_ms, payload }`.
//! 3. **Snapshot + delta rules** - the first message on a channel is a
//!    snapshot that replaces UI state; later deltas apply in sequence or the
//!    UI requests a fresh snapshot.
//! 4. **Versioning** - [`IPC_PROTOCOL_VERSION`] is exported to TypeScript and
//!    bumped for breaking wire changes; additive changes keep the version.

#![forbid(unsafe_code)]

pub mod about;
pub mod desktop;
mod event;
pub mod mobile;
pub mod playback;
pub mod sample;
pub mod search;
pub mod torrent;
pub mod update;

pub use about::ThirdPartyNoticesDto;
pub use desktop::{
    AppPlatformDto, CODE_DESKTOP_AUTOSTART_FAILED, DesktopSettingsDto, ExternalSourceDto,
    ExternalSourceEvent, MAX_EXTERNAL_FILE_NAME_CHARS, MAX_NOTIFICATION_RENDERED_CHARS,
    MAX_NOTIFICATION_TEMPLATE_CHARS, MAX_SHELL_LABEL_CHARS, MESSAGE_DESKTOP_AUTOSTART_FAILED,
    NOTIFICATION_NAME_PLACEHOLDER, ShellLabelsDto, current_platform, desktop_from_dto,
    desktop_to_dto, render_notification, validate_external_source, validate_shell_labels,
};
pub use event::EventEnvelope;
pub use mobile::{
    CODE_MOBILE_PERMISSION_FAILED, CODE_MOBILE_UNAVAILABLE, CODE_MOBILE_UNSUPPORTED,
    DynamicColorDto, DynamicColorSchemeDto, MESSAGE_MOBILE_PERMISSION_FAILED,
    MESSAGE_MOBILE_UNAVAILABLE, MESSAGE_MOBILE_UNSUPPORTED, MobileBatteryDto, MobileBlockerDto,
    MobileForegroundDto, MobileNetworkDto, MobilePermissionDto, MobilePermissionStateDto,
    MobilePermissionsDto, MobileSettingsDto, MobileStatusDto, MobileStorageDto, MobileTransportDto,
    RULE_MOBILE_CONTROLLER, RULE_MOBILE_NOT_ANDROID, RULE_MOBILE_PERMISSION_BUSY,
    RULE_MOBILE_PERMISSION_REJECTED, RULE_MOBILE_PLATFORM, SafeAreaInsetsDto, blocker_to_dto,
    mobile_permission_failed, mobile_settings_from_dto, mobile_settings_to_dto, mobile_unavailable,
    mobile_unsupported,
};
pub use playback::{
    CODE_PLAYBACK_EXTERNAL_LAUNCH_FAILED, CODE_PLAYBACK_EXTERNAL_REJECTED,
    CODE_PLAYBACK_NOT_ACTIVE, CODE_PLAYBACK_PLAYER_FAILED, CODE_PLAYBACK_STREAM_FAILED,
    ExternalHandoffDto, MESSAGE_PLAYBACK_EXTERNAL_LAUNCH_FAILED,
    MESSAGE_PLAYBACK_EXTERNAL_REJECTED, MESSAGE_PLAYBACK_NOT_ACTIVE,
    MESSAGE_PLAYBACK_PLAYER_FAILED, MESSAGE_PLAYBACK_STREAM_FAILED, PlaybackAvailabilityDto,
    PlaybackControlDto, PlaybackErrorDto, PlaybackPlaylistEntryDto, PlaybackProgressDto,
    PlaybackReportDto, PlaybackSnapshotDto, PlaybackStreamEvent, PlaybackSubtitleDto,
    PlaybackTrackDto, availability_to_dto, control_from_dto, error_to_dto, external_handoff_to_dto,
    parse_external_source, playlist_entry_to_dto, progress_to_dto, report_from_dto,
    snapshot_to_dto, subtitle_to_dto, track_to_dto,
};
pub use sample::{
    SAMPLE_DELTA_SEQ, SAMPLE_MAX_INCREMENT, SAMPLE_MAX_LABEL_CHARS, SAMPLE_SNAPSHOT_SEQ,
    SampleDelta, SampleRequest, SampleResponse, SampleSnapshot, SampleStreamEvent,
    sample_roundtrip,
};
pub use search::{
    CODE_SEARCH_CANCELLED, CODE_SEARCH_DOWNLOAD_FAILED, CODE_SEARCH_INVALID_QUERY,
    CODE_SEARCH_PROVIDER_FAILED, CODE_SEARCH_RATE_LIMITED, CODE_SEARCH_UNAVAILABLE,
    CODE_SECRET_UNAVAILABLE, ConnectionInfoDto, DegradedIndexerDto, MESSAGE_SEARCH_CANCELLED,
    MESSAGE_SEARCH_DOWNLOAD_FAILED, MESSAGE_SEARCH_INVALID_QUERY, MESSAGE_SEARCH_KEY_MISSING,
    MESSAGE_SEARCH_PROVIDER_FAILED, MESSAGE_SEARCH_RATE_LIMITED, MESSAGE_SEARCH_UNAVAILABLE,
    MESSAGE_SECRET_UNAVAILABLE, SearchProviderCapabilitiesDto, SearchProviderInfoDto,
    SearchProviderStatusDto, SearchRequestDto, SearchResponseDto, SearchResultDto,
    SearchSettingsDto, connection_info_to_dto, parse_provider, search_provider_info_to_dto,
    search_request_from_dto, search_response_to_dto, search_settings_from_dto,
    search_settings_to_dto,
};
pub use swarm_domain::{
    AppError, CODE_INTERNAL, CODE_INVALID_REQUEST, CODE_IPC_UNAVAILABLE, MESSAGE_INTERNAL,
    MESSAGE_INVALID_REQUEST, MESSAGE_IPC_UNAVAILABLE,
};
pub use torrent::{
    AddTorrentRequestDto, AdvancedSettingsDto, CompletionActionsDto, CoreDeltaDto, CoreSnapshotDto,
    CoreStreamEvent, CreateTorrentRequestDto, CreatedTorrentDto, GlobalStatsDto, LabelDto,
    MAX_TORRENT_FILE_DTO_BYTES, NetworkSettingsDto, PathsSettingsDto, PeerDto, PieceMapDto,
    PreviewRequest, ProgramActionDto, QueueLimitsDto, SeedGoalDto, SettingsDto, SpeedLimitsDto,
    SpeedPointDto, SpeedScheduleDto, SpeedSettingsDto, TorrentDetailsDto, TorrentDto,
    TorrentFileDto, TorrentPreviewDto, UiSettingsDto, WatchSettingsDto, WebSeedDto,
};
pub use update::{
    CODE_UPDATE_BUSY, CODE_UPDATE_CANCELLED, CODE_UPDATE_CHECK_FAILED, CODE_UPDATE_DISABLED,
    CODE_UPDATE_DOWNLOAD_FAILED, CODE_UPDATE_INSTALL_FAILED, CODE_UPDATE_NOT_READY,
    CODE_UPDATE_UNCONFIGURED, CODE_UPDATE_UNSUPPORTED, MAX_UPDATE_RELEASE_DATE_CHARS,
    MAX_UPDATE_RELEASE_NOTES_CHARS, MAX_UPDATE_VERSION_CHARS, MESSAGE_UPDATE_BUSY,
    MESSAGE_UPDATE_CANCELLED, MESSAGE_UPDATE_CHECK_FAILED, MESSAGE_UPDATE_DISABLED,
    MESSAGE_UPDATE_DOWNLOAD_FAILED, MESSAGE_UPDATE_INSTALL_FAILED, MESSAGE_UPDATE_NOT_READY,
    MESSAGE_UPDATE_UNCONFIGURED, MESSAGE_UPDATE_UNSUPPORTED, RULE_UPDATE_BUSY,
    RULE_UPDATE_CANCELLED, RULE_UPDATE_DISABLED, RULE_UPDATE_DOWNLOAD_SIZE, RULE_UPDATE_HTTP,
    RULE_UPDATE_INSTALL, RULE_UPDATE_INTERFACE_UNSUPPORTED, RULE_UPDATE_INVALID_RESPONSE,
    RULE_UPDATE_NETWORK, RULE_UPDATE_NOT_READY, RULE_UPDATE_SIGNATURE, RULE_UPDATE_TIMEOUT,
    RULE_UPDATE_UNCONFIGURED, RULE_UPDATE_UNSUPPORTED, RULE_UPDATE_UNSUPPORTED_FORMAT,
    UpdateChannelDto, UpdatePhaseDto, UpdateSettingsDto, UpdateStatusDto, UpdateStreamEvent,
    sanitize_update_release_date, sanitize_update_release_notes, sanitize_update_version,
    update_busy, update_cancelled, update_check_failed, update_disabled, update_download_failed,
    update_install_failed, update_not_ready, update_settings_from_dto, update_settings_to_dto,
    update_unconfigured, update_unsupported,
};

/// Wire protocol version carried by every [`EventEnvelope`].
///
/// Bumped only for breaking changes to the envelope, a command signature, an
/// event payload, or the meaning of an existing error code. Additive changes
/// (new commands, new optional fields, new event variants, new error codes)
/// keep the version; consumers must ignore unknown fields and unknown event
/// variants. See `docs/architecture.md` §4 for the full policy.
pub const IPC_PROTOCOL_VERSION: u32 = 1;
