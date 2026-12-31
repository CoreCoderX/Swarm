//! Tauri Specta wiring, IPC commands, and binding export helpers.
//!
//! `builder()` is the single list of commands exposed to the UI. The runtime
//! registers its `invoke_handler()` and `export_bindings()` renders the same
//! builder to TypeScript, so the committed bindings cannot describe a
//! different command set than the shell serves. Commands stay thin: DTO
//! conversion lives in `swarm-ipc` and all behavior lives in `swarm-core`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use specta_typescript::Typescript;
use swarm_core::{Core, CoreEvent, ExternalHandoff, FileSelection, SpeedLimits};
use swarm_domain::{AppError, FileIndex, InfoHash, Rate, Secret};
use swarm_ipc::ThirdPartyNoticesDto;
use swarm_ipc::desktop::{
    AppPlatformDto, DesktopSettingsDto, ExternalSourceEvent, ShellLabelsDto, current_platform,
    desktop_from_dto,
};
use swarm_ipc::mobile::{
    DynamicColorDto, MobilePermissionDto, MobileSettingsDto, MobileStatusDto,
    RULE_MOBILE_NOT_ANDROID, SafeAreaInsetsDto, mobile_settings_from_dto, mobile_unsupported,
};
use swarm_ipc::playback::{
    CODE_PLAYBACK_EXTERNAL_LAUNCH_FAILED, ExternalHandoffDto,
    MESSAGE_PLAYBACK_EXTERNAL_LAUNCH_FAILED, PlaybackControlDto, PlaybackPlaylistEntryDto,
    PlaybackReportDto, PlaybackSnapshotDto, PlaybackStreamEvent, PlaybackSurfaceRectDto,
    control_from_dto, external_handoff_to_dto, parse_external_source, playlist_entry_to_dto,
    progress_to_dto, report_from_dto, snapshot_to_dto,
};
use swarm_ipc::search::{
    ConnectionInfoDto, SearchProviderInfoDto, SearchRequestDto, SearchResponseDto,
    SearchSettingsDto, connection_info_to_dto, parse_provider, search_provider_info_to_dto,
    search_request_from_dto, search_response_to_dto, search_settings_from_dto,
};
use swarm_ipc::torrent::{
    AddTorrentRequestDto, AdvancedSettingsDto, CompletionActionsDto, CoreSnapshotDto,
    CoreStreamEvent, CreateTorrentRequestDto, CreatedTorrentDto, GlobalStatsDto, LabelDto,
    NetworkSettingsDto, PathsSettingsDto, PeerDto, PieceMapDto, PreviewRequest, QueueLimitsDto,
    SeedGoalDto, SettingsDto, SpeedLimitsDto, SpeedPointDto, SpeedSettingsDto, TorrentDetailsDto,
    TorrentDto, TorrentFileDto, TorrentPreviewDto, UiSettingsDto, WatchSettingsDto, WebSeedDto,
    add_request_from_dto, advanced_from_dto, completion_from_dto, core_error,
    create_request_from_dto, created_to_dto, file_priorities_from_tokens, file_to_dto,
    global_stats_to_dto, label_to_dto, network_from_dto, parse_info_hash, parse_optional_path,
    parse_source, paths_from_dto, peer_to_dto, piece_map_to_dto, preview_to_dto,
    queue_limits_from_dto, seed_goal_from_dto, settings_to_dto, speed_point_to_dto,
    speed_settings_from_dto, torrent_dto, tracker_status_to_dto, ui_from_dto, watch_from_dto,
    web_seed_to_dto,
};
use swarm_ipc::update::{
    UpdateSettingsDto, UpdateStatusDto, UpdateStreamEvent, update_settings_from_dto,
};
use swarm_ipc::{
    EventEnvelope, IPC_PROTOCOL_VERSION, SampleRequest, SampleResponse, SampleStreamEvent,
    sample_roundtrip,
};
use tauri::Runtime;
use tauri::State;
use tauri::ipc::Channel;
use tauri_specta::{Builder, collect_commands};

use crate::core_stream::{CoreStreamCache, spawn_core_forwarder};
use crate::state::AppState;
use crate::update::{ChannelEventSink, UpdateEventSink};

/// Largest viewport report accepted over IPC.
///
/// The viewport normally contains only rendered rows plus open overlays; the
/// cap protects the forwarder from an unbounded subscriber request.
const MAX_VIEWPORT_HASHES: usize = 256;

/// Committed TypeScript bindings, resolved from the crate root so the path is
/// independent of the working directory the generator runs in.
#[must_use]
pub fn bindings_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/lib/ipc/bindings.ts")
}

/// Builds the Specta builder describing every Swarm command and shared type.
///
/// Generic over the Tauri runtime so integration tests can exercise the same
/// command list on `tauri::test::MockRuntime` while the app uses `tauri::Wry`.
#[must_use]
pub fn builder<R: Runtime>() -> Builder<R> {
    Builder::<R>::new()
        .commands(collect_commands![
            ipc_sample_roundtrip,
            core_subscribe,
            core_set_viewport,
            core_stats,
            torrent_list,
            torrent_get,
            torrent_preview,
            torrent_add,
            torrent_pause,
            torrent_resume,
            torrent_force_start,
            torrent_force_recheck,
            torrent_remove,
            torrent_set_file_selection,
            torrent_set_file_priorities,
            torrent_details,
            torrent_peers,
            torrent_trackers,
            torrent_set_trackers,
            torrent_piece_map,
            torrent_speed_history,
            torrent_set_rate_limits,
            torrent_set_seed_goal,
            torrent_set_labels,
            torrent_set_queue_order,
            torrent_create,
            labels_list,
            labels_delete,
            settings_get,
            settings_set_queue,
            settings_set_speed,
            settings_set_seeding,
            settings_set_completion,
            settings_set_network,
            settings_set_paths,
            settings_set_ui,
            settings_set_advanced,
            settings_set_watch,
            settings_set_search,
            settings_set_desktop,
            settings_set_update,
            settings_set_mobile,
            update_status,
            update_subscribe,
            update_check,
            update_download_and_install,
            update_cancel,
            app_platform,
            mobile_status,
            mobile_request_permission,
            mobile_safe_area_insets,
            mobile_dynamic_color,
            third_party_notices,
            desktop_set_labels,
            external_sources_subscribe,
            search,
            search_cancel,
            search_download,
            search_providers,
            search_set_prowlarr_key,
            search_clear_prowlarr_key,
            search_set_torznab_key,
            search_clear_torznab_key,
            search_test_prowlarr,
            search_test_torznab,
            playback_subscribe,
            playback_playlist,
            playback_open,
            playback_close,
            playback_control,
            playback_report,
            playback_state,
            playback_external,
            playback_surface,
        ])
        // `AppError` is the error arm of every `Result`, and the default
        // `Throw` error mode does not render error types on its own. Exporting
        // it explicitly gives the UI a typed error envelope.
        .typ::<AppError>()
        .typ::<CoreStreamEvent>()
        .typ::<EventEnvelope<CoreStreamEvent>>()
        .typ::<PlaybackStreamEvent>()
        .typ::<EventEnvelope<PlaybackStreamEvent>>()
        .typ::<ExternalSourceEvent>()
        .typ::<EventEnvelope<ExternalSourceEvent>>()
        .typ::<UpdateStreamEvent>()
        .typ::<EventEnvelope<UpdateStreamEvent>>()
        .constant("IPC_PROTOCOL_VERSION", IPC_PROTOCOL_VERSION)
}

/// Writes the generated TypeScript bindings to `path`.
///
/// # Errors
///
/// Returns the Specta export error when command/type metadata cannot be
/// rendered or the file cannot be written.
pub fn export_bindings(path: &Path) -> Result<(), specta_typescript::Error> {
    builder::<tauri::Wry>().export(Typescript::default(), path)
}

/// Fails when the committed bindings differ from freshly generated output.
///
/// Generation goes to a unique file in the OS temporary directory and is
/// removed before returning, so a check never modifies the repository.
///
/// # Errors
///
/// Returns a human-readable explanation when the bindings are missing, stale,
/// or cannot be generated.
pub fn check_bindings() -> Result<(), String> {
    let target = bindings_path();
    let temp = std::env::temp_dir().join(format!("swarm-ipc-bindings-{}.ts", std::process::id()));
    let export_result = export_bindings(&temp);
    if let Err(error) = export_result {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("cannot generate IPC bindings: {error}"));
    }
    let generated = std::fs::read(&temp);
    let _ = std::fs::remove_file(&temp);
    let generated = generated.map_err(|error| {
        format!(
            "cannot read generated IPC bindings at {}: {error}",
            temp.display()
        )
    })?;
    let committed = match std::fs::read(&target) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "{} is missing; run `just bindings` and commit the result",
                target.display()
            ));
        }
        Err(error) => {
            return Err(format!(
                "cannot read committed IPC bindings at {}: {error}",
                target.display()
            ));
        }
    };
    if committed != generated {
        return Err(format!(
            "{} is stale; run `just bindings` and commit the result",
            target.display()
        ));
    }
    Ok(())
}

/// Validates a sample request, streams a snapshot and a delta on `on_event`,
/// and returns the projected response.
///
/// Diagnostic command that proves the typed command, error envelope, and
/// channel event envelope round-trip end to end.
///
/// # Errors
///
/// Returns `invalid_request` when `request` fails validation, or `internal`
/// when an envelope cannot be delivered on `on_event`.
// Tauri command arguments are owned because the macro deserializes them from
// the invoke body, and `Channel` is only accepted by value.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn ipc_sample_roundtrip(
    request: SampleRequest,
    on_event: Channel<EventEnvelope<SampleStreamEvent>>,
) -> Result<SampleResponse, AppError> {
    let (response, envelopes) = sample_roundtrip(&request, current_time_ms())?;
    for envelope in envelopes {
        on_event
            .send(envelope)
            .map_err(|_| AppError::internal("channel_send"))?;
    }
    Ok(response)
}

/// Subscribes to core list changes: sends an initial snapshot (seq 1) on the
/// channel and returns it, then forwards coalesced deltas derived from core
/// events.
///
/// # Errors
///
/// Returns the core error envelope when the list cannot be read, or `internal`
/// when the snapshot cannot be delivered.
#[tauri::command]
pub async fn core_subscribe(
    state: State<'_, AppState>,
    on_event: Channel<EventEnvelope<CoreStreamEvent>>,
) -> Result<CoreSnapshotDto, AppError> {
    let core = Arc::clone(&state.core().await?);
    // Subscribe before listing so no change between the snapshot and the
    // forwarder loop is lost.
    let receiver = core.subscribe();
    let snapshots = core.list().await.map_err(|error| core_error(&error))?;
    let entries: Vec<(InfoHash, TorrentDto)> = snapshots
        .iter()
        .map(|snapshot| (snapshot.info_hash, torrent_dto(snapshot)))
        .collect();
    let snapshot = CoreSnapshotDto {
        torrents: entries.iter().map(|(_, row)| row.clone()).collect(),
    };
    let envelope = EventEnvelope::new(
        1,
        current_time_ms(),
        CoreStreamEvent::Snapshot {
            snapshot: snapshot.clone(),
        },
    );
    on_event
        .send(envelope)
        .map_err(|_| AppError::internal("channel_send"))?;
    spawn_core_forwarder(
        core,
        on_event,
        receiver,
        CoreStreamCache::new(entries),
        state.viewport(),
    );
    Ok(snapshot)
}

/// Reports which torrent rows the UI is rendering (plus any open overlays) so
/// statistics updates are limited to visible rows.
///
/// An empty list is a valid viewport (nothing visible); it is not the same as
/// the pre-report all-rows default. Duplicate hashes are collapsed in order.
///
/// # Errors
///
/// Returns `invalid_request` when more than 256 hashes are supplied or any
/// entry is not a valid info hash.
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri commands receive owned State and deserialized argument values"
)]
#[tauri::command]
pub fn core_set_viewport(
    state: State<'_, AppState>,
    info_hashes: Vec<String>,
) -> Result<(), AppError> {
    let count = info_hashes.len();
    if count > MAX_VIEWPORT_HASHES {
        return Err(AppError::invalid_request("info_hashes", "too_many"));
    }
    let mut seen = HashSet::with_capacity(count);
    let mut hashes = Vec::with_capacity(count);
    for raw in info_hashes {
        let hash = parse_info_hash(&raw)?;
        if seen.insert(hash) {
            hashes.push(hash);
        }
    }
    state.viewport().set(Some(Arc::from(hashes)));
    Ok(())
}

/// Returns aggregate session statistics and speed history.
///
/// # Errors
///
/// Returns the core error envelope when statistics cannot be read.
#[tauri::command]
pub async fn core_stats(state: State<'_, AppState>) -> Result<GlobalStatsDto, AppError> {
    let totals = state
        .core()
        .await?
        .global_stats()
        .await
        .map_err(|error| core_error(&error))?;
    Ok(global_stats_to_dto(&totals))
}

/// Lists every managed torrent in queue order.
///
/// # Errors
///
/// Returns the core error envelope when the list cannot be read.
#[tauri::command]
pub async fn torrent_list(state: State<'_, AppState>) -> Result<Vec<TorrentDto>, AppError> {
    let snapshots = state
        .core()
        .await?
        .list()
        .await
        .map_err(|error| core_error(&error))?;
    Ok(snapshots.iter().map(torrent_dto).collect())
}

/// Returns one managed torrent.
///
/// # Errors
///
/// Returns `torrent_not_found` when the info hash is unknown.
#[tauri::command]
pub async fn torrent_get(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let snapshot = state
        .core()
        .await?
        .snapshot(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Previews a torrent source without adding it.
///
/// # Errors
///
/// Returns validation or engine error envelopes.
#[tauri::command]
pub async fn torrent_preview(
    state: State<'_, AppState>,
    request: PreviewRequest,
) -> Result<TorrentPreviewDto, AppError> {
    let source = parse_source(&request.source_kind, &request.source, request.file_bytes)?;
    let output_folder = parse_optional_path(request.output_folder);
    let preview = state
        .core()
        .await?
        .preview(source, output_folder, request.trackers)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(preview_to_dto(&preview))
}

/// Adds a torrent and returns its list row.
///
/// # Errors
///
/// Returns validation, duplicate, or engine error envelopes.
#[tauri::command]
pub async fn torrent_add(
    state: State<'_, AppState>,
    request: AddTorrentRequestDto,
) -> Result<TorrentDto, AppError> {
    let request = add_request_from_dto(request)?;
    let snapshot = state
        .core()
        .await?
        .add(request)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Pauses a torrent.
///
/// # Errors
///
/// Returns `torrent_not_found` when the info hash is unknown.
#[tauri::command]
pub async fn torrent_pause(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let snapshot = state
        .core()
        .await?
        .pause(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Resumes a torrent under queue rules.
///
/// # Errors
///
/// Returns `torrent_not_found` when the info hash is unknown.
#[tauri::command]
pub async fn torrent_resume(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let snapshot = state
        .core()
        .await?
        .resume(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Force-starts a torrent, bypassing active-slot limits.
///
/// # Errors
///
/// Returns `torrent_not_found` when the info hash is unknown.
#[tauri::command]
pub async fn torrent_force_start(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let snapshot = state
        .core()
        .await?
        .force_start(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Re-checks a torrent's files on disk.
///
/// # Errors
///
/// Returns `torrent_not_found` or an engine error envelope.
#[tauri::command]
pub async fn torrent_force_recheck(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let snapshot = state
        .core()
        .await?
        .force_recheck(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Removes a torrent, optionally deleting its downloaded files.
///
/// # Errors
///
/// Returns `torrent_not_found` or an engine error envelope.
#[tauri::command]
pub async fn torrent_remove(
    state: State<'_, AppState>,
    info_hash: String,
    delete_files: bool,
) -> Result<(), AppError> {
    let hash = parse_info_hash(&info_hash)?;
    state
        .core()
        .await?
        .remove(hash, delete_files)
        .await
        .map_err(|error| core_error(&error))
}

/// Replaces the selected file set of a managed torrent.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or engine error envelopes.
#[tauri::command]
pub async fn torrent_set_file_selection(
    state: State<'_, AppState>,
    info_hash: String,
    files: Option<Vec<u32>>,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let selection = match files {
        None => FileSelection::All,
        Some(indices) => FileSelection::Selected(indices.into_iter().map(FileIndex::new).collect()),
    };
    let snapshot = state
        .core()
        .await?
        .set_file_selection(hash, selection)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Replaces the per-file priority tiers of a managed torrent.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or engine error envelopes.
#[tauri::command]
pub async fn torrent_set_file_priorities(
    state: State<'_, AppState>,
    info_hash: String,
    priorities: Vec<String>,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let priorities = file_priorities_from_tokens(&priorities)?;
    let snapshot = state
        .core()
        .await?
        .set_file_priorities(hash, priorities)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Returns files, trackers, peers, piece map, and speed history for a torrent.
///
/// # Errors
///
/// Returns validation or `torrent_not_found` error envelopes.
#[tauri::command]
pub async fn torrent_details(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<TorrentDetailsDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let core = state.core().await?;
    let snapshot = core
        .snapshot(hash)
        .await
        .map_err(|error| core_error(&error))?;
    let files: Vec<TorrentFileDto> = core
        .files(hash)
        .await
        .map_err(|error| core_error(&error))?
        .iter()
        .map(file_to_dto)
        .collect();
    let trackers = core.trackers(hash).await.unwrap_or_default();
    let tracker_statuses = core
        .tracker_statuses(hash)
        .await
        .unwrap_or_default()
        .iter()
        .map(tracker_status_to_dto)
        .collect();
    let peers: Vec<PeerDto> = core
        .peers(hash)
        .await
        .unwrap_or_default()
        .iter()
        .map(peer_to_dto)
        .collect();
    let web_seeds: Vec<WebSeedDto> = core
        .web_seeds(hash)
        .await
        .unwrap_or_default()
        .iter()
        .map(web_seed_to_dto)
        .collect();
    let piece_map = core.piece_map(hash).await.map_or_else(
        |_| PieceMapDto {
            piece_length: 0,
            total_pieces: 0,
            have_count: 0,
            pieces: Vec::new(),
            availability: Vec::new(),
        },
        |map| piece_map_to_dto(&map),
    );
    let speed_history = core
        .speed_history(hash)
        .await
        .map_err(|error| core_error(&error))?
        .iter()
        .map(speed_point_to_dto)
        .collect();
    Ok(TorrentDetailsDto {
        torrent: torrent_dto(&snapshot),
        files,
        trackers,
        tracker_statuses,
        peers,
        web_seeds,
        piece_map,
        speed_history,
    })
}

/// Returns live peers for a torrent.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or engine error envelopes.
#[tauri::command]
pub async fn torrent_peers(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<Vec<PeerDto>, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let peers = state
        .core()
        .await?
        .peers(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(peers.iter().map(peer_to_dto).collect())
}

/// Returns the tracker list for a torrent.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or engine error envelopes.
#[tauri::command]
pub async fn torrent_trackers(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<Vec<String>, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    state
        .core()
        .await?
        .trackers(hash)
        .await
        .map_err(|error| core_error(&error))
}

/// Replaces the tracker list for a torrent.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or engine error envelopes.
#[tauri::command]
pub async fn torrent_set_trackers(
    state: State<'_, AppState>,
    info_hash: String,
    trackers: Vec<String>,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let snapshot = state
        .core()
        .await?
        .set_trackers(hash, trackers)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Returns the piece have-map for a torrent.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or engine error envelopes.
#[tauri::command]
pub async fn torrent_piece_map(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<PieceMapDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let map = state
        .core()
        .await?
        .piece_map(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(piece_map_to_dto(&map))
}

/// Returns recent speed-history samples for a torrent.
///
/// # Errors
///
/// Returns validation or `torrent_not_found` error envelopes.
#[tauri::command]
pub async fn torrent_speed_history(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<Vec<SpeedPointDto>, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let samples = state
        .core()
        .await?
        .speed_history(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(samples.iter().map(speed_point_to_dto).collect())
}

/// Sets or clears a torrent's per-torrent transfer limit override.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or engine error envelopes.
#[tauri::command]
pub async fn torrent_set_rate_limits(
    state: State<'_, AppState>,
    info_hash: String,
    limits: Option<SpeedLimitsDto>,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let limits =
        limits.map(|dto| SpeedLimits::new(Rate::new(dto.download_bps), Rate::new(dto.upload_bps)));
    let snapshot = state
        .core()
        .await?
        .set_torrent_rate_limits(hash, limits)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Sets or clears a torrent's seeding-goal override.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or engine error envelopes.
#[tauri::command]
pub async fn torrent_set_seed_goal(
    state: State<'_, AppState>,
    info_hash: String,
    goal: Option<SeedGoalDto>,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let goal = match goal {
        Some(dto) => Some(seed_goal_from_dto(&dto)?),
        None => None,
    };
    let snapshot = state
        .core()
        .await?
        .set_seed_goal(hash, goal)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Replaces the complete label set of a torrent.
///
/// # Errors
///
/// Returns validation or `torrent_not_found` error envelopes.
#[tauri::command]
pub async fn torrent_set_labels(
    state: State<'_, AppState>,
    info_hash: String,
    labels: Vec<String>,
) -> Result<TorrentDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let snapshot = state
        .core()
        .await?
        .set_labels(hash, labels)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Rewrites the queue order; `order` must contain every managed torrent once.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn torrent_set_queue_order(
    state: State<'_, AppState>,
    order: Vec<String>,
) -> Result<(), AppError> {
    let mut parsed: Vec<InfoHash> = Vec::with_capacity(order.len());
    for raw in &order {
        parsed.push(parse_info_hash(raw)?);
    }
    state
        .core()
        .await?
        .set_queue_order(&parsed)
        .await
        .map_err(|error| core_error(&error))
}

/// Creates a `.torrent` file from a local file or folder.
///
/// # Errors
///
/// Returns validation or engine error envelopes.
#[tauri::command]
pub async fn torrent_create(
    state: State<'_, AppState>,
    request: CreateTorrentRequestDto,
) -> Result<CreatedTorrentDto, AppError> {
    let created = state
        .core()
        .await?
        .create_torrent(create_request_from_dto(request))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(created_to_dto(&created))
}

/// Lists labels currently attached to at least one torrent.
///
/// # Errors
///
/// Returns the core error envelope when labels cannot be read.
#[tauri::command]
pub async fn labels_list(state: State<'_, AppState>) -> Result<Vec<LabelDto>, AppError> {
    let labels = state
        .core()
        .await?
        .list_labels()
        .await
        .map_err(|error| core_error(&error))?;
    Ok(labels.iter().map(label_to_dto).collect())
}

/// Deletes a label from every torrent.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn labels_delete(state: State<'_, AppState>, name: String) -> Result<bool, AppError> {
    state
        .core()
        .await?
        .delete_label(name)
        .await
        .map_err(|error| core_error(&error))
}

/// Returns all persisted settings.
///
/// # Errors
///
/// Returns the core error envelope when settings cannot be read.
#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .settings()
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists new queue limits.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_queue(
    state: State<'_, AppState>,
    limits: QueueLimitsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .set_queue_limits(queue_limits_from_dto(limits))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists new speed limits and schedule.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_speed(
    state: State<'_, AppState>,
    speed: SpeedSettingsDto,
) -> Result<SettingsDto, AppError> {
    let speed = speed_settings_from_dto(speed)?;
    let settings = state
        .core()
        .await?
        .set_speed_settings(speed)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists a new default seeding goal.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_seeding(
    state: State<'_, AppState>,
    goal: SeedGoalDto,
) -> Result<SettingsDto, AppError> {
    let goal = seed_goal_from_dto(&goal)?;
    let settings = state
        .core()
        .await?
        .set_seeding_default(goal)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists completion actions.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_completion(
    state: State<'_, AppState>,
    actions: CompletionActionsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .set_completion_actions(completion_from_dto(actions))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists network, BitTorrent, proxy, and interface settings.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_network(
    state: State<'_, AppState>,
    network: NetworkSettingsDto,
) -> Result<SettingsDto, AppError> {
    let network = network_from_dto(network)?;
    let settings = state
        .core()
        .await?
        .set_network_settings(network)
        .await
        .map_err(|error| core_error(&error))?;
    state
        .update()
        .await?
        .set_network(settings.network.clone())
        .await?;
    Ok(settings_to_dto(&settings))
}

/// Persists download path settings.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_paths(
    state: State<'_, AppState>,
    paths: PathsSettingsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .set_paths_settings(paths_from_dto(paths))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists UI appearance preferences.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_ui(
    state: State<'_, AppState>,
    ui: UiSettingsDto,
) -> Result<SettingsDto, AppError> {
    let ui = ui_from_dto(&ui)?;
    let settings = state
        .core()
        .await?
        .set_ui_settings(ui)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists advanced engine settings.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_advanced(
    state: State<'_, AppState>,
    advanced: AdvancedSettingsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .set_advanced_settings(advanced_from_dto(advanced))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists watch-folder settings.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_watch(
    state: State<'_, AppState>,
    watch: WatchSettingsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .set_watch_settings(watch_from_dto(watch))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists search provider settings (toggles and URLs, never API keys).
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_search(
    state: State<'_, AppState>,
    search: SearchSettingsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .set_search_settings(search_settings_from_dto(search))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Persists desktop shell preferences and reconciles OS login-item state.
///
/// # Errors
///
/// Returns `desktop_autostart_failed` when the OS registration cannot be
/// updated, or validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_desktop(
    state: State<'_, AppState>,
    desktop: DesktopSettingsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .desktop()
        .await?
        .set_settings(desktop_from_dto(desktop))
        .await?;
    Ok(settings_to_dto(&settings))
}

/// Persists update preferences and applies them to the update controller.
///
/// # Errors
///
/// Returns persistence error envelopes when settings cannot be saved.
#[tauri::command]
pub async fn settings_set_update(
    state: State<'_, AppState>,
    update: UpdateSettingsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .set_update_settings(update_settings_from_dto(update))
        .await
        .map_err(|error| core_error(&error))?;
    state.update().await?.set_settings(settings.update).await?;
    Ok(settings_to_dto(&settings))
}

/// Persists mobile transfer restriction preferences.
///
/// # Errors
///
/// Returns validation or persistence error envelopes.
#[tauri::command]
pub async fn settings_set_mobile(
    state: State<'_, AppState>,
    mobile: MobileSettingsDto,
) -> Result<SettingsDto, AppError> {
    let settings = state
        .core()
        .await?
        .set_mobile_settings(mobile_settings_from_dto(mobile))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(settings_to_dto(&settings))
}

/// Returns the current update status.
///
/// # Errors
///
/// Returns an internal error envelope when the update controller is stopped.
#[tauri::command]
pub async fn update_status(state: State<'_, AppState>) -> Result<UpdateStatusDto, AppError> {
    state.update().await?.status().await
}

/// Subscribes the UI to update status envelopes and returns the snapshot.
///
/// # Errors
///
/// Returns an internal error envelope when the channel cannot be registered.
#[tauri::command]
pub async fn update_subscribe(
    state: State<'_, AppState>,
    on_event: Channel<EventEnvelope<UpdateStreamEvent>>,
) -> Result<UpdateStatusDto, AppError> {
    let sink: Arc<dyn UpdateEventSink> = Arc::new(ChannelEventSink::new(on_event));
    state.update().await?.subscribe(sink).await
}

/// Checks the selected release channel for an update.
///
/// # Errors
///
/// Returns a disabled, unconfigured, unsupported, busy, or not-ready update
/// envelope.
#[tauri::command]
pub async fn update_check(state: State<'_, AppState>) -> Result<UpdateStatusDto, AppError> {
    state.update().await?.check().await
}

/// Downloads and installs the announced update.
///
/// # Errors
///
/// Returns a disabled, unconfigured, unsupported, busy, or not-ready update
/// envelope.
#[tauri::command]
pub async fn update_download_and_install(
    state: State<'_, AppState>,
) -> Result<UpdateStatusDto, AppError> {
    state.update().await?.download_and_install().await
}

/// Cancels an active update check or download.
///
/// # Errors
///
/// Returns a disabled, unconfigured, unsupported, or not-ready update envelope.
#[tauri::command]
pub async fn update_cancel(state: State<'_, AppState>) -> Result<UpdateStatusDto, AppError> {
    state.update().await?.cancel().await
}

/// Returns the platform family the UI is running on.
///
/// The UI uses this to show the desktop-only integration settings on desktop
/// and an explicit platform note on Android instead of dead controls. Linux
/// Flatpak sandboxes report `flatpak` so start-on-login is disabled with an
/// explanatory note.
#[tauri::command]
pub fn app_platform() -> AppPlatformDto {
    current_platform()
}

/// Returns live Android platform status, or a benign unsupported status on
/// other platforms.
///
/// # Errors
///
/// Returns the mobile controller error envelope when the controller is stopped
/// or startup failed.
#[tauri::command]
pub async fn mobile_status(state: State<'_, AppState>) -> Result<MobileStatusDto, AppError> {
    let Some(mobile) = state.mobile().await? else {
        return Ok(MobileStatusDto::unsupported());
    };
    mobile.status().await
}

/// Requests an Android runtime permission and returns the updated status.
///
/// # Errors
///
/// Returns `mobile_unsupported` on non-Android platforms,
/// `mobile_permission_failed` when the request is already in progress or the
/// platform rejects it, or the mobile controller error envelope.
#[tauri::command]
pub async fn mobile_request_permission(
    state: State<'_, AppState>,
    permission: MobilePermissionDto,
) -> Result<MobileStatusDto, AppError> {
    let Some(mobile) = state.mobile().await? else {
        return Err(mobile_unsupported(RULE_MOBILE_NOT_ANDROID));
    };
    mobile.request_permission(permission).await
}

/// Returns the Android system bar and display cutout insets in CSS pixels.
///
/// Returns zeros on desktop and in development builds without a mobile
/// controller, so the UI can call it unconditionally and keep the CSS
/// `env(safe-area-inset-*)` fallback.
///
/// # Errors
///
/// Returns the mobile controller error envelope when startup failed.
#[tauri::command]
pub async fn mobile_safe_area_insets(
    state: State<'_, AppState>,
) -> Result<SafeAreaInsetsDto, AppError> {
    let Some(mobile) = state.mobile().await? else {
        return Ok(SafeAreaInsetsDto::default());
    };
    Ok(mobile.safe_area_insets().await)
}

/// Returns the Android Material You system dynamic-color roles.
///
/// Returns an unavailable payload on desktop, on Android releases before 14,
/// and when the platform palette is unavailable or malformed, so the UI can
/// call it unconditionally and keep the seed palette as its fallback.
///
/// # Errors
///
/// Returns the mobile controller error envelope when startup failed.
#[tauri::command]
pub async fn mobile_dynamic_color(state: State<'_, AppState>) -> Result<DynamicColorDto, AppError> {
    let Some(mobile) = state.mobile().await? else {
        return Ok(DynamicColorDto::default());
    };
    Ok(mobile.dynamic_color().await)
}

/// Returns the application version and bundled third-party license notices.
///
/// The notices are compiled from the generated report so an installed build
/// always ships the notices matching its dependencies.
#[tauri::command]
pub fn third_party_notices() -> ThirdPartyNoticesDto {
    ThirdPartyNoticesDto {
        version: env!("CARGO_PKG_VERSION").to_string(),
        text: include_str!("../../../../docs/licenses/THIRD-PARTY-NOTICES.txt").to_string(),
    }
}

/// Applies localized tray and notification labels supplied by the UI catalog.
///
/// # Errors
///
/// Returns validation error envelopes when a label is empty, over-long, or
/// contains control characters.
#[tauri::command]
pub async fn desktop_set_labels(
    state: State<'_, AppState>,
    labels: ShellLabelsDto,
) -> Result<(), AppError> {
    state.desktop().await?.set_labels(labels).await
}

/// Subscribes the UI to external sources opened through the OS.
///
/// # Errors
///
/// Returns an internal error envelope when the snapshot cannot be delivered.
// Tauri injects `State` by value and it is not consumed by this command.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub async fn external_sources_subscribe(
    state: State<'_, AppState>,
    on_event: Channel<EventEnvelope<ExternalSourceEvent>>,
) -> Result<(), AppError> {
    state.desktop().await?.subscribe_external(on_event)
}

/// Runs an aggregate search across enabled providers, cancelling any search
/// already in flight.
///
/// # Errors
///
/// Returns `search_invalid_query`, `search_cancelled`, or internal error
/// envelopes.
#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    request: SearchRequestDto,
) -> Result<SearchResponseDto, AppError> {
    let request = search_request_from_dto(request)?;
    let response = state
        .core()
        .await?
        .search(request)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(search_response_to_dto(&response))
}

/// Cancels the in-flight search, if any.
///
/// # Errors
///
/// Returns an internal error envelope when the core is shutting down.
// Tauri injects `State` by value and it is not consumed by this command.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub async fn search_cancel(state: State<'_, AppState>) -> Result<(), AppError> {
    state
        .core()
        .await?
        .cancel_search()
        .map_err(|error| core_error(&error))
}

/// Downloads a validated search result by provider token and opaque result
/// id, then adds it to the torrent list.
///
/// # Errors
///
/// Returns `search_download_failed` (or a typed provider error code),
/// `search_cancelled`, or an add-path error envelope.
#[tauri::command]
pub async fn search_download(
    state: State<'_, AppState>,
    provider: String,
    result_id: String,
) -> Result<TorrentDto, AppError> {
    let provider = parse_provider(&provider)?;
    let snapshot = state
        .core()
        .await?
        .download_search_result(provider, &result_id)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(torrent_dto(&snapshot))
}

/// Reports provider configuration and readiness without exposing API keys.
///
/// # Errors
///
/// Returns an internal error envelope when settings cannot be read.
#[tauri::command]
pub async fn search_providers(
    state: State<'_, AppState>,
) -> Result<Vec<SearchProviderInfoDto>, AppError> {
    let infos = state
        .core()
        .await?
        .search_providers()
        .await
        .map_err(|error| core_error(&error))?;
    Ok(infos.iter().map(search_provider_info_to_dto).collect())
}

/// Stores the Prowlarr API key in the OS secret store (write-only).
///
/// # Errors
///
/// Returns validation, `secret_unavailable`, or internal error envelopes. The
/// key value is never returned or included in errors.
#[tauri::command]
pub async fn search_set_prowlarr_key(
    state: State<'_, AppState>,
    api_key: String,
) -> Result<(), AppError> {
    state
        .core()
        .await?
        .set_prowlarr_api_key(Secret::new(api_key))
        .await
        .map_err(|error| core_error(&error))
}

/// Deletes the stored Prowlarr API key (an absent entry succeeds).
///
/// # Errors
///
/// Returns `secret_unavailable` or an internal error envelope.
#[tauri::command]
pub async fn search_clear_prowlarr_key(state: State<'_, AppState>) -> Result<(), AppError> {
    state
        .core()
        .await?
        .clear_prowlarr_api_key()
        .await
        .map_err(|error| core_error(&error))
}

/// Stores the optional Torznab API key in the OS secret store (write-only).
///
/// # Errors
///
/// Returns validation, `secret_unavailable`, or internal error envelopes. The
/// key value is never returned or included in errors.
#[tauri::command]
pub async fn search_set_torznab_key(
    state: State<'_, AppState>,
    api_key: String,
) -> Result<(), AppError> {
    state
        .core()
        .await?
        .set_torznab_api_key(Secret::new(api_key))
        .await
        .map_err(|error| core_error(&error))
}

/// Deletes the stored Torznab API key (an absent entry succeeds).
///
/// # Errors
///
/// Returns `secret_unavailable` or an internal error envelope.
#[tauri::command]
pub async fn search_clear_torznab_key(state: State<'_, AppState>) -> Result<(), AppError> {
    state
        .core()
        .await?
        .clear_torznab_api_key()
        .await
        .map_err(|error| core_error(&error))
}

/// Tests the persisted Prowlarr URL and stored API key.
///
/// # Errors
///
/// Returns an invalid-request envelope when no URL is configured,
/// `secret_unavailable` when the key is missing or the store fails, or a typed
/// provider error code.
#[tauri::command]
pub async fn search_test_prowlarr(
    state: State<'_, AppState>,
) -> Result<ConnectionInfoDto, AppError> {
    let info = state
        .core()
        .await?
        .test_prowlarr_connection()
        .await
        .map_err(|error| core_error(&error))?;
    Ok(connection_info_to_dto(&info))
}

/// Tests the persisted Torznab URL and optional stored API key.
///
/// # Errors
///
/// Returns an invalid-request envelope when no URL is configured,
/// `secret_unavailable` when the store fails, or a typed provider error code.
#[tauri::command]
pub async fn search_test_torznab(
    state: State<'_, AppState>,
) -> Result<ConnectionInfoDto, AppError> {
    let info = state
        .core()
        .await?
        .test_torznab_connection()
        .await
        .map_err(|error| core_error(&error))?;
    Ok(connection_info_to_dto(&info))
}

/// Subscribes to playback changes and progress: sends an initial snapshot
/// (seq 1) on the channel and returns it, then forwards core playback events.
///
/// # Errors
///
/// Returns the core error envelope when state cannot be read, or `internal`
/// when the snapshot cannot be delivered.
#[tauri::command]
pub async fn playback_subscribe(
    state: State<'_, AppState>,
    on_event: Channel<EventEnvelope<PlaybackStreamEvent>>,
) -> Result<Option<PlaybackSnapshotDto>, AppError> {
    let core = Arc::clone(&state.core().await?);
    // Subscribe before reading state so no change between the snapshot and the
    // forwarder loop is lost.
    let receiver = core.subscribe();
    let snapshot = core
        .playback_state()
        .await
        .map_err(|error| core_error(&error))?;
    let initial = snapshot.as_ref().map(snapshot_to_dto);
    let envelope = EventEnvelope::new(
        1,
        current_time_ms(),
        PlaybackStreamEvent::Snapshot {
            snapshot: initial.clone(),
        },
    );
    on_event
        .send(envelope)
        .map_err(|_| AppError::internal("channel_send"))?;
    spawn_playback_forwarder(core, on_event, receiver);
    Ok(initial)
}

fn spawn_playback_forwarder(
    core: Arc<Core>,
    channel: Channel<EventEnvelope<PlaybackStreamEvent>>,
    mut events: tokio::sync::broadcast::Receiver<CoreEvent>,
) {
    tauri::async_runtime::spawn(async move {
        let mut seq: u64 = 1;
        loop {
            let payload = match events.recv().await {
                Ok(event) => playback_stream_event(event),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // Recover from missed events with an authoritative state
                    // read rather than replaying stale deltas.
                    let Ok(snapshot) = core.playback_state().await else {
                        continue;
                    };
                    Some(PlaybackStreamEvent::Changed {
                        snapshot: snapshot.as_ref().map(snapshot_to_dto),
                        at_ms: current_time_ms(),
                    })
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            };
            let Some(payload) = payload else {
                continue;
            };
            seq = seq.saturating_add(1);
            let envelope = EventEnvelope::new(seq, current_time_ms(), payload);
            if channel.send(envelope).is_err() {
                break;
            }
        }
    });
}

fn playback_stream_event(event: CoreEvent) -> Option<PlaybackStreamEvent> {
    match event {
        CoreEvent::PlaybackChanged { snapshot, at_ms } => Some(PlaybackStreamEvent::Changed {
            snapshot: snapshot.as_deref().map(snapshot_to_dto),
            at_ms,
        }),
        CoreEvent::PlaybackProgress { progress, at_ms } => Some(PlaybackStreamEvent::Progress {
            progress: progress_to_dto(&progress),
            at_ms,
        }),
        _ => None,
    }
}

/// Lists the playable media playlist for a torrent in natural episode order.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or playback error envelopes.
#[tauri::command]
pub async fn playback_playlist(
    state: State<'_, AppState>,
    info_hash: String,
) -> Result<Vec<PlaybackPlaylistEntryDto>, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let entries = state
        .core()
        .await?
        .playback_playlist(hash)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(entries.iter().map(playlist_entry_to_dto).collect())
}

/// Opens a playback session for one file, persisting any previous session.
///
/// # Errors
///
/// Returns validation, `torrent_not_found`, or playback error envelopes.
#[tauri::command]
pub async fn playback_open(
    state: State<'_, AppState>,
    info_hash: String,
    file_index: u32,
    autoplay: bool,
) -> Result<PlaybackSnapshotDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let snapshot = state
        .core()
        .await?
        .playback_open(hash, FileIndex::new(file_index), autoplay)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(snapshot_to_dto(&snapshot))
}

/// Closes the active playback session and persists its position.
///
/// # Errors
///
/// Returns the playback error envelope when the session cannot be persisted.
#[tauri::command]
pub async fn playback_close(state: State<'_, AppState>) -> Result<(), AppError> {
    state
        .core()
        .await?
        .playback_close()
        .await
        .map_err(|error| core_error(&error))
}

/// Dispatches a playback control intent to the active session.
///
/// # Errors
///
/// Returns `playback_not_active`, validation, or player error envelopes.
#[tauri::command]
pub async fn playback_control(
    state: State<'_, AppState>,
    control: PlaybackControlDto,
) -> Result<PlaybackSnapshotDto, AppError> {
    let snapshot = state
        .core()
        .await?
        .playback_control(control_from_dto(control))
        .await
        .map_err(|error| core_error(&error))?;
    Ok(snapshot_to_dto(&snapshot))
}

/// Applies a Tier 1 UI telemetry report for the active playback session.
///
/// # Errors
///
/// Returns validation or playback error envelopes.
#[tauri::command]
pub async fn playback_report(
    state: State<'_, AppState>,
    report: PlaybackReportDto,
) -> Result<Option<PlaybackSnapshotDto>, AppError> {
    let report = report_from_dto(report)?;
    let snapshot = state
        .core()
        .await?
        .playback_report(report)
        .await
        .map_err(|error| core_error(&error))?;
    Ok(snapshot.as_ref().map(snapshot_to_dto))
}

/// Returns the active playback snapshot, if any.
///
/// # Errors
///
/// Returns the core error envelope when the core is shutting down.
#[tauri::command]
pub async fn playback_state(
    state: State<'_, AppState>,
) -> Result<Option<PlaybackSnapshotDto>, AppError> {
    let snapshot = state
        .core()
        .await?
        .playback_state()
        .await
        .map_err(|error| core_error(&error))?;
    Ok(snapshot.as_ref().map(snapshot_to_dto))
}

/// Validates and launches an external-player handoff for one torrent file.
///
/// The core validates the target; this command only forwards the validated
/// target to the platform launcher. The local path or loopback URL is never
/// returned to the WebView.
///
/// # Errors
///
/// Returns validation, `playback_external_rejected`, or
/// `playback_external_launch_failed` error envelopes.
#[tauri::command]
pub async fn playback_external(
    state: State<'_, AppState>,
    info_hash: String,
    file_index: u32,
    source: String,
) -> Result<ExternalHandoffDto, AppError> {
    let hash = parse_info_hash(&info_hash)?;
    let source = parse_external_source(&source)?;
    let handoff = state
        .core()
        .await?
        .playback_external(hash, FileIndex::new(file_index), source)
        .await
        .map_err(|error| core_error(&error))?;
    launch_external(&state, &handoff).await?;
    Ok(external_handoff_to_dto(&handoff))
}

/// Reports the UI placeholder rectangle for the native Windows libmpv surface.
///
/// `rect` is in CSS pixels relative to the WebView viewport; `null` hides the
/// native surface. The command is a no-op when no Windows player was injected
/// (missing `libmpv-2.dll`, Tier 1 playback, Android, macOS, Linux).
#[tauri::command]
// Tauri's command extractor implements `CommandArg` only for owned
// `State<'_, T>` (tauri 2.13.1 `src/state.rs`), not `&State`; the value is a
// borrowed guard so pass-by-value is required here.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri CommandArg is implemented for owned State<'_, AppState>, not &State"
)]
pub fn playback_surface(state: State<'_, AppState>, rect: Option<PlaybackSurfaceRectDto>) {
    let Some(player) = state.windows_player() else {
        return;
    };
    player.set_surface(rect.map(|rect| tauri_plugin_player_windows::SurfaceRect {
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
    }));
}

fn external_launch_failed(rule: &str) -> AppError {
    AppError::new(
        CODE_PLAYBACK_EXTERNAL_LAUNCH_FAILED,
        MESSAGE_PLAYBACK_EXTERNAL_LAUNCH_FAILED,
    )
    .with_detail("rule", rule)
}

#[cfg(not(target_os = "android"))]
async fn launch_external(
    _state: &State<'_, AppState>,
    handoff: &ExternalHandoff,
) -> Result<(), AppError> {
    let command = swarm_stream::build_external_command(&handoff.target)
        .map_err(|error| external_launch_failed(error.rule()))?;
    tauri::async_runtime::spawn_blocking(move || run_external_command(command))
        .await
        .map_err(|_| external_launch_failed("blocking_failed"))?
}

#[cfg(not(target_os = "android"))]
fn run_external_command(mut command: std::process::Command) -> Result<(), AppError> {
    let child = command
        .spawn()
        .map_err(|_| external_launch_failed("spawn_failed"))?;
    // `explorer.exe` commonly exits with status 1 after handing the target to
    // the shell broker, so on Windows a successful spawn is the launch result.
    #[cfg(target_os = "windows")]
    {
        drop(child);
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut child = child;
        let status = child
            .wait()
            .map_err(|_| external_launch_failed("wait_failed"))?;
        if status.success() {
            Ok(())
        } else {
            Err(external_launch_failed("wait_failed"))
        }
    }
}

#[cfg(target_os = "android")]
async fn launch_external(
    state: &State<'_, AppState>,
    handoff: &ExternalHandoff,
) -> Result<(), AppError> {
    let Some(player) = state.player().await? else {
        return Err(external_launch_failed("unsupported_platform"));
    };
    let Some(argument) = handoff.target.argument_str() else {
        return Err(external_launch_failed("invalid_character"));
    };
    let result = if handoff.target.is_loopback_url() {
        player.open_external_url(argument).await
    } else {
        player.open_external_path(argument).await
    };
    result.map_err(|error| external_launch_failed(&error.code))
}

pub(crate) fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}
