//! Per-subscription core stream state and delta batching.
//!
//! The forwarder keeps an authoritative row cache for every subscription. A
//! client-visible viewport (the rows the UI is currently rendering, plus any
//! open detail/overlay rows) limits statistics deltas to rows that are actually
//! on screen; structural changes are still forwarded for every row so list
//! order, filtering, and selection stay correct. Every delta batch is chunked
//! under the 64 KiB IPC budget.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use swarm_core::{Core, CoreEvent, TorrentStatsSnapshot};
use swarm_domain::InfoHash;
use swarm_ipc::EventEnvelope;
use swarm_ipc::torrent::{CoreDeltaDto, CoreStreamEvent, TorrentDto, apply_torrent_stats};
use tauri::ipc::Channel;
use tokio::sync::{broadcast, watch};

use crate::state::ViewportState;

/// Maximum serialized size of one delta envelope (including its envelope).
pub(crate) const MAX_DELTA_CHUNK_BYTES: usize = 64 * 1024;

/// Conservative room reserved for the envelope fields and JSON punctuation
/// around a delta's `removed` and `upserted` arrays.
const ENVELOPE_OVERHEAD_BYTES: usize = 512;

/// Minimum interval between statistics-only flushes to the UI.
const STATS_FLUSH_INTERVAL: Duration = Duration::from_millis(250);

/// A client viewport: `None` means every row (before the first viewport report
/// and in tests); `Some` contains the currently relevant info hashes.
type Viewport = Option<Arc<[InfoHash]>>;

/// Cached authoritative rows and the last row sent to this subscriber.
pub(crate) struct CoreStreamCache {
    rows: Vec<TorrentDto>,
    hashes: Vec<InfoHash>,
    sent: BTreeMap<InfoHash, TorrentDto>,
}

impl CoreStreamCache {
    /// Builds the cache from the initial snapshot in queue order.
    ///
    /// The snapshot itself is the client's starting state, so every row is
    /// recorded as already sent.
    #[must_use]
    pub(crate) fn new(entries: Vec<(InfoHash, TorrentDto)>) -> Self {
        let mut rows = Vec::with_capacity(entries.len());
        let mut hashes = Vec::with_capacity(entries.len());
        let mut sent = BTreeMap::new();
        for (hash, row) in entries {
            hashes.push(hash);
            sent.insert(hash, row.clone());
            rows.push(row);
        }
        Self { rows, hashes, sent }
    }

    /// Applies a full statistics batch in queue order.
    ///
    /// Returns `false` when the batch does not match the cached row set exactly
    /// (row count, hashes, or order), signalling that the forwarder must reload
    /// the authoritative list instead of applying a partial batch.
    pub(crate) fn apply_stats(&mut self, stats: &[TorrentStatsSnapshot]) -> bool {
        if stats.len() != self.rows.len() {
            return false;
        }
        for (position, snapshot) in stats.iter().enumerate() {
            if self.hashes.get(position) != Some(&snapshot.info_hash) {
                return false;
            }
        }
        for (position, snapshot) in stats.iter().enumerate() {
            let Some(row) = self.rows.get_mut(position) else {
                return false;
            };
            apply_torrent_stats(row, snapshot.state, &snapshot.stats);
        }
        true
    }

    /// Returns deltas for viewport rows whose cached state differs from what
    /// this subscriber was last sent.
    ///
    /// Used after statistics batches and viewport changes. Non-viewport rows
    /// retain their last-sent baseline so they catch up when scrolled into view.
    pub(crate) fn catch_up(&mut self, viewport: Option<&[InfoHash]>) -> Vec<CoreDeltaDto> {
        let viewport = viewport_set(viewport);
        let mut upserted = Vec::new();
        let Self {
            rows, hashes, sent, ..
        } = self;
        for (hash, row) in hashes.iter().zip(rows.iter()) {
            if !viewport_contains(viewport.as_ref(), *hash) {
                continue;
            }
            if sent.get(hash) != Some(row) {
                upserted.push(row.clone());
                sent.insert(*hash, row.clone());
            }
        }
        chunk_delta(Vec::new(), upserted)
    }

    /// Applies a freshly listed row set and returns structural and viewport
    /// deltas.
    ///
    /// Additions and removals are always sent. Non-viewport rows only send when
    /// a structural field changed; statistics-only changes are deferred until
    /// the row enters the viewport.
    pub(crate) fn refresh(
        &mut self,
        entries: Vec<(InfoHash, TorrentDto)>,
        viewport: Option<&[InfoHash]>,
    ) -> Vec<CoreDeltaDto> {
        let mut rows = Vec::with_capacity(entries.len());
        let mut hashes = Vec::with_capacity(entries.len());
        let mut present = HashSet::with_capacity(entries.len());
        for (hash, row) in entries {
            present.insert(hash);
            hashes.push(hash);
            rows.push(row);
        }
        let removed: Vec<String> = self
            .sent
            .keys()
            .filter(|hash| !present.contains(hash))
            .map(|hash| hash.to_hex())
            .collect();
        self.sent.retain(|hash, _| present.contains(hash));
        self.rows = rows;
        self.hashes = hashes;

        let viewport = viewport_set(viewport);
        let mut upserted = Vec::new();
        let Self {
            rows, hashes, sent, ..
        } = self;
        for (hash, row) in hashes.iter().zip(rows.iter()) {
            let should_send = match sent.get(hash) {
                None => true,
                Some(previous) => {
                    if viewport_contains(viewport.as_ref(), *hash) {
                        row != previous
                    } else {
                        !same_structural_fields(row, previous)
                    }
                }
            };
            if should_send {
                upserted.push(row.clone());
                sent.insert(*hash, row.clone());
            }
        }
        chunk_delta(removed, upserted)
    }
}

/// Converts a viewport slice into a lookup set; `None` means all rows.
fn viewport_set(viewport: Option<&[InfoHash]>) -> Option<HashSet<InfoHash>> {
    viewport.map(|hashes| hashes.iter().copied().collect())
}

fn viewport_contains(viewport: Option<&HashSet<InfoHash>>, hash: InfoHash) -> bool {
    viewport.is_none_or(|hashes| hashes.contains(&hash))
}

/// Compares every row field that is not derived from a statistics sample.
fn same_structural_fields(left: &TorrentDto, right: &TorrentDto) -> bool {
    left.info_hash == right.info_hash
        && left.name == right.name
        && left.output_folder == right.output_folder
        && left.queue_position == right.queue_position
        && left.state == right.state
        && left.force_start == right.force_start
        && left.total_bytes == right.total_bytes
        && left.seed_goal == right.seed_goal
        && left.seed_goal_reached == right.seed_goal_reached
        && left.labels == right.labels
        && left.added_at_ms == right.added_at_ms
        && left.rate_limits == right.rate_limits
}

/// Splits removed hashes and upserted rows into delta batches whose serialized
/// envelopes stay within [`MAX_DELTA_CHUNK_BYTES`] whenever each individual
/// item fits. Oversized single items are emitted alone in their own batch.
fn chunk_delta(removed: Vec<String>, upserted: Vec<TorrentDto>) -> Vec<CoreDeltaDto> {
    let item_budget = MAX_DELTA_CHUNK_BYTES.saturating_sub(ENVELOPE_OVERHEAD_BYTES);
    let mut batches = Vec::new();
    let mut current = CoreDeltaDto {
        upserted: Vec::new(),
        removed: Vec::new(),
    };
    let mut used = 0usize;

    for hash in removed {
        let cost = hash.len().saturating_add(3);
        if !is_empty(&current) && used.saturating_add(cost) > item_budget {
            batches.push(std::mem::replace(&mut current, empty_delta()));
            used = 0;
        }
        current.removed.push(hash);
        used = used.saturating_add(cost);
    }
    for row in upserted {
        let cost = serde_json::to_vec(&row)
            .map_or(usize::MAX, |bytes| bytes.len())
            .saturating_add(1);
        if !is_empty(&current) && used.saturating_add(cost) > item_budget {
            batches.push(std::mem::replace(&mut current, empty_delta()));
            used = 0;
        }
        current.upserted.push(row);
        used = used.saturating_add(cost);
    }
    if !is_empty(&current) {
        batches.push(current);
    }
    batches
}

fn empty_delta() -> CoreDeltaDto {
    CoreDeltaDto {
        upserted: Vec::new(),
        removed: Vec::new(),
    }
}

fn is_empty(delta: &CoreDeltaDto) -> bool {
    delta.removed.is_empty() && delta.upserted.is_empty()
}

/// Spawns the per-subscription forwarder that turns core events into stream
/// envelopes.
pub(crate) fn spawn_core_forwarder(
    core: Arc<Core>,
    channel: Channel<EventEnvelope<CoreStreamEvent>>,
    events: broadcast::Receiver<CoreEvent>,
    cache: CoreStreamCache,
    viewports: &ViewportState,
) {
    let viewport_rx = viewports.subscribe();
    tauri::async_runtime::spawn(run_forwarder(core, channel, events, cache, viewport_rx));
}

async fn run_forwarder(
    core: Arc<Core>,
    channel: Channel<EventEnvelope<CoreStreamEvent>>,
    mut events: broadcast::Receiver<CoreEvent>,
    mut cache: CoreStreamCache,
    mut viewport_rx: watch::Receiver<Viewport>,
) {
    let mut seq: u64 = 1;
    let mut current_viewport = viewport_rx.borrow_and_update().clone();
    let mut viewport_open = true;
    let mut pending_stats: Option<Arc<[TorrentStatsSnapshot]>> = None;
    let mut stats_dirty = false;
    let mut needs_refresh = false;
    let mut last_stats_flush: Option<tokio::time::Instant> = None;

    loop {
        if viewport_open && viewport_rx.has_changed().unwrap_or(false) {
            let next = viewport_rx.borrow_and_update().clone();
            if next != current_viewport {
                current_viewport = next;
                stats_dirty = true;
            }
        }

        if needs_refresh {
            needs_refresh = false;
            if let Some(deltas) =
                refresh_cache(&core, &mut cache, current_viewport.as_deref()).await
            {
                if !send_deltas(&channel, &mut seq, deltas) {
                    break;
                }
                // The list was read after the triggering events, so it is at
                // least as fresh as any statistics batch drained with them.
                // Later events remain queued on the broadcast channel.
                pending_stats = None;
                stats_dirty = false;
            }
            continue;
        }

        if stats_dirty {
            let now = tokio::time::Instant::now();
            let due = last_stats_flush.is_none_or(|last| now >= last + STATS_FLUSH_INTERVAL);
            if due {
                if let Some(stats) = pending_stats.take()
                    && !cache.apply_stats(&stats)
                {
                    needs_refresh = true;
                    continue;
                }
                let deltas = cache.catch_up(current_viewport.as_deref());
                let had_deltas = !deltas.is_empty();
                if !send_deltas(&channel, &mut seq, deltas) {
                    break;
                }
                if had_deltas {
                    last_stats_flush = Some(now);
                }
                stats_dirty = false;
                continue;
            }
        }

        let deadline = last_stats_flush.map(|last| last + STATS_FLUSH_INTERVAL);
        tokio::select! {
            biased;
            result = events.recv() => {
                match result {
                    Ok(event) => {
                        observe_event(event, &mut pending_stats, &mut needs_refresh);
                        if !drain_events(&mut events, &mut pending_stats, &mut needs_refresh) {
                            return;
                        }
                        if pending_stats.is_some() {
                            stats_dirty = true;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        tracing::warn!(
                            operation = "core_stream",
                            rule = "lagged",
                            "core stream subscriber lagged; refreshing authoritative list"
                        );
                        needs_refresh = true;
                        pending_stats = None;
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            changed = viewport_rx.changed(), if viewport_open => {
                match changed {
                    Ok(()) => {
                        let next = viewport_rx.borrow_and_update().clone();
                        if next != current_viewport {
                            current_viewport = next;
                            stats_dirty = true;
                        }
                    }
                    Err(_) => viewport_open = false,
                }
            }
            () = wait_for_deadline(deadline), if stats_dirty => {}
        }
    }
}

async fn wait_for_deadline(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending::<()>().await,
    }
}

async fn refresh_cache(
    core: &Core,
    cache: &mut CoreStreamCache,
    viewport: Option<&[InfoHash]>,
) -> Option<Vec<CoreDeltaDto>> {
    if let Ok(snapshots) = core.list().await {
        let entries = snapshots
            .iter()
            .map(|snapshot| (snapshot.info_hash, torrent_row(snapshot)))
            .collect();
        Some(cache.refresh(entries, viewport))
    } else {
        tracing::warn!(
            operation = "core_stream_refresh",
            rule = "list_failed",
            "core stream refresh failed"
        );
        None
    }
}

/// Drains queued broadcast events; returns `false` when the broadcast closed.
fn drain_events(
    events: &mut broadcast::Receiver<CoreEvent>,
    pending_stats: &mut Option<Arc<[TorrentStatsSnapshot]>>,
    needs_refresh: &mut bool,
) -> bool {
    loop {
        match events.try_recv() {
            Ok(event) => observe_event(event, pending_stats, needs_refresh),
            Err(broadcast::error::TryRecvError::Empty) => return true,
            Err(broadcast::error::TryRecvError::Lagged(_)) => {
                *needs_refresh = true;
                *pending_stats = None;
            }
            Err(broadcast::error::TryRecvError::Closed) => return false,
        }
    }
}

fn observe_event(
    event: CoreEvent,
    pending_stats: &mut Option<Arc<[TorrentStatsSnapshot]>>,
    needs_refresh: &mut bool,
) {
    match event {
        CoreEvent::StatsUpdated { stats, .. } => *pending_stats = Some(stats),
        CoreEvent::PlaybackChanged { .. }
        | CoreEvent::PlaybackProgress { .. }
        | CoreEvent::SpeedLimitsChanged { .. } => {}
        _ => *needs_refresh = true,
    }
}

/// Sends delta batches with contiguous sequence numbers; returns `false` when
/// the channel is closed.
fn send_deltas(
    channel: &Channel<EventEnvelope<CoreStreamEvent>>,
    seq: &mut u64,
    deltas: Vec<CoreDeltaDto>,
) -> bool {
    for delta in deltas {
        *seq = seq.saturating_add(1);
        let envelope = EventEnvelope::new(
            *seq,
            crate::ipc::current_time_ms(),
            CoreStreamEvent::Delta { delta },
        );
        if channel.send(envelope).is_err() {
            return false;
        }
    }
    true
}

fn torrent_row(snapshot: &swarm_core::TorrentSnapshot) -> TorrentDto {
    swarm_ipc::torrent::torrent_dto(snapshot)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;
    use swarm_domain::{Bytes, Rate, TorrentState};
    use swarm_engine::TorrentStats;

    fn hash(byte: u8) -> InfoHash {
        InfoHash::from_bytes([byte; 20])
    }

    fn dto(byte: u8, position: u64) -> TorrentDto {
        let mut row = TorrentDto {
            info_hash: hash(byte).to_hex(),
            name: format!("torrent-{byte}"),
            output_folder: "C:/downloads".to_owned(),
            queue_position: position,
            state: "downloading".to_owned(),
            force_start: false,
            total_bytes: 1_000,
            progress_bytes: 100,
            downloaded_bytes: 100,
            uploaded_bytes: 0,
            download_speed_bps: 10,
            upload_speed_bps: 0,
            finished: false,
            progress: 10.0,
            ratio: 0.0,
            eta_seconds: Some(90),
            seed_goal: swarm_ipc::torrent::SeedGoalDto {
                ratio: None,
                time_minutes: None,
                action: "none".to_owned(),
            },
            seed_goal_reached: false,
            labels: Vec::new(),
            added_at_ms: 1,
            rate_limits: None,
        };
        apply_torrent_stats(&mut row, TorrentState::Downloading, &stats(100));
        row
    }

    fn stats(progress: u64) -> TorrentStats {
        TorrentStats {
            state: TorrentState::Downloading,
            total_bytes: Bytes::new(1_000),
            progress_bytes: Bytes::new(progress),
            downloaded_bytes: Bytes::new(progress),
            uploaded_bytes: Bytes::new(0),
            download_speed_bps: Rate::new(10),
            upload_speed_bps: Rate::new(0),
            finished: false,
        }
    }

    fn snapshot(byte: u8, state: TorrentState, progress: u64) -> TorrentStatsSnapshot {
        TorrentStatsSnapshot {
            info_hash: hash(byte),
            state,
            stats: TorrentStats {
                state,
                ..stats(progress)
            },
        }
    }

    fn cache_with(bytes: &[u8]) -> CoreStreamCache {
        let entries = bytes
            .iter()
            .enumerate()
            .map(|(position, byte)| {
                (
                    hash(*byte),
                    dto(*byte, u64::try_from(position).expect("position")),
                )
            })
            .collect();
        CoreStreamCache::new(entries)
    }

    #[test]
    fn stats_delta_only_emits_visible_rows_and_catches_up_when_viewport_moves() {
        let mut cache = cache_with(&[1, 2, 3]);
        let all_stats = vec![
            snapshot(1, TorrentState::Downloading, 200),
            snapshot(2, TorrentState::Downloading, 300),
            snapshot(3, TorrentState::Downloading, 400),
        ];
        assert!(cache.apply_stats(&all_stats));
        let visible = [hash(1)];
        let batches = cache.catch_up(Some(&visible));
        assert_eq!(batches.len(), 1);
        let delta = batches.first().expect("one delta");
        assert_eq!(delta.removed, Vec::<String>::new());
        assert_eq!(delta.upserted.len(), 1);
        let row = delta.upserted.first().expect("visible row");
        assert_eq!(row.info_hash, hash(1).to_hex());
        assert_eq!(row.progress_bytes, 200);

        let repeated = cache.catch_up(Some(&visible));
        assert!(repeated.is_empty(), "unchanged visible rows are suppressed");

        let moved = [hash(2)];
        let batches = cache.catch_up(Some(&moved));
        let delta = batches.first().expect("moved viewport delta");
        assert_eq!(delta.upserted.len(), 1);
        let row = delta.upserted.first().expect("newly visible row");
        assert_eq!(row.info_hash, hash(2).to_hex());
        assert_eq!(
            row.progress_bytes, 300,
            "row catches up to its latest stats"
        );

        let all = cache.catch_up(None);
        let upserted: Vec<String> = all
            .iter()
            .flat_map(|delta| delta.upserted.iter().map(|row| row.info_hash.clone()))
            .collect();
        assert_eq!(upserted, vec![hash(3).to_hex()]);
        assert_eq!(cache.catch_up(None), Vec::<CoreDeltaDto>::new());
    }

    #[test]
    fn stats_must_match_the_cached_row_set_and_queue_order() {
        let mut cache = cache_with(&[1, 2]);
        assert!(!cache.apply_stats(&[snapshot(1, TorrentState::Downloading, 200)]));
        assert!(!cache.apply_stats(&[
            snapshot(1, TorrentState::Downloading, 200),
            snapshot(3, TorrentState::Downloading, 200),
        ]));
        assert!(
            !cache.apply_stats(&[
                snapshot(2, TorrentState::Downloading, 200),
                snapshot(1, TorrentState::Downloading, 200),
            ]),
            "out-of-order batches force a refresh"
        );
        assert_eq!(cache.catch_up(None), Vec::<CoreDeltaDto>::new());
    }

    #[test]
    fn refresh_sends_structural_changes_for_hidden_rows_and_defers_stats() {
        let mut cache = cache_with(&[1, 2, 3]);
        let mut row2 = dto(2, 1);
        row2.labels.push("linux".to_owned());
        row2.queue_position = 2;
        let mut row3 = dto(3, 2);
        apply_torrent_stats(&mut row3, TorrentState::Downloading, &stats(900));
        let row4 = dto(4, 3);
        let next = vec![
            (hash(2), row2.clone()),
            (hash(3), row3),
            (hash(4), row4.clone()),
        ];
        let visible = [hash(1)];
        let batches = cache.refresh(next, Some(&visible));
        let removed: Vec<String> = batches
            .iter()
            .flat_map(|delta| delta.removed.iter().cloned())
            .collect();
        assert_eq!(removed, vec![hash(1).to_hex()]);
        let upserted: Vec<String> = batches
            .iter()
            .flat_map(|delta| delta.upserted.iter().map(|row| row.info_hash.clone()))
            .collect();
        assert_eq!(
            upserted,
            vec![hash(2).to_hex(), hash(4).to_hex()],
            "structural change and addition are sent immediately; hidden stats are not"
        );
        let updated_row2 = batches
            .iter()
            .flat_map(|delta| delta.upserted.iter())
            .find(|row| row.info_hash == hash(2).to_hex())
            .expect("row 2 updated");
        assert_eq!(updated_row2.labels, vec!["linux".to_owned()]);

        let moved = [hash(3)];
        let catch_up = cache.catch_up(Some(&moved));
        let row = catch_up
            .first()
            .and_then(|delta| delta.upserted.first())
            .expect("row 3 catches up");
        assert_eq!(row.progress_bytes, 900);
    }

    #[test]
    fn refresh_detects_queue_order_changes_and_empty_reports() {
        let mut cache = cache_with(&[1, 2]);
        let next = vec![(hash(2), dto(2, 0)), (hash(1), dto(1, 1))];
        let batches = cache.refresh(next, Some(&[]));
        let upserted: Vec<String> = batches
            .iter()
            .flat_map(|delta| delta.upserted.iter().map(|row| row.info_hash.clone()))
            .collect();
        assert_eq!(upserted, vec![hash(2).to_hex(), hash(1).to_hex()]);
        assert_eq!(cache.catch_up(Some(&[])), Vec::<CoreDeltaDto>::new());
    }

    #[test]
    fn delta_chunks_stay_within_the_envelope_budget_and_preserve_order() {
        let mut upserted = Vec::new();
        for index in 0..80u8 {
            let mut row = dto(index.wrapping_add(1), u64::from(index));
            row.name = "n".repeat(1_000);
            upserted.push(row);
        }
        let removed: Vec<String> = (0..80u8)
            .map(|index| hash(index.wrapping_add(128)).to_hex())
            .collect();
        let batches = chunk_delta(removed.clone(), upserted.clone());
        assert!(batches.len() > 1, "large deltas are split");
        let mut seen_removed = Vec::new();
        let mut seen_upserted = Vec::new();
        for (index, delta) in batches.iter().enumerate() {
            let envelope = EventEnvelope::new(
                u64::try_from(index).expect("index") + 1,
                1_700_000_000_000,
                CoreStreamEvent::Delta {
                    delta: delta.clone(),
                },
            );
            let bytes = serde_json::to_vec(&envelope).expect("serialize envelope");
            assert!(
                bytes.len() <= MAX_DELTA_CHUNK_BYTES,
                "batch {index} is {} bytes",
                bytes.len()
            );
            seen_removed.extend(delta.removed.iter().cloned());
            seen_upserted.extend(delta.upserted.iter().map(|row| row.info_hash.clone()));
        }
        assert_eq!(seen_removed, removed);
        let expected: Vec<String> = upserted.iter().map(|row| row.info_hash.clone()).collect();
        assert_eq!(seen_upserted, expected);
    }

    #[test]
    fn an_oversized_single_item_is_emitted_alone() {
        let mut huge = dto(7, 0);
        huge.name = "x".repeat(70 * 1024);
        let small = dto(8, 1);
        let batches = chunk_delta(Vec::new(), vec![huge.clone(), small.clone()]);
        assert_eq!(batches.len(), 2);
        let first = batches.first().expect("first batch");
        assert_eq!(first.upserted, vec![huge]);
        let second = batches.get(1).expect("second batch");
        assert_eq!(second.upserted, vec![small]);
    }

    #[test]
    fn viewport_default_none_means_every_row() {
        let mut cache = cache_with(&[1, 2]);
        let stats = vec![
            snapshot(1, TorrentState::Downloading, 700),
            snapshot(2, TorrentState::Downloading, 800),
        ];
        assert!(cache.apply_stats(&stats));
        let batches = cache.catch_up(None);
        let count: usize = batches.iter().map(|delta| delta.upserted.len()).sum();
        assert_eq!(count, 2);
    }

    #[test]
    fn snapshot_conversion_matches_expected_json_shape() {
        let value = serde_json::to_value(dto(1, 0)).expect("row serializes");
        assert_eq!(value.get("infoHash"), Some(&json!(hash(1).to_hex())));
        assert_eq!(value.get("state"), Some(&json!("downloading")));
    }

    #[test]
    fn viewport_state_only_notifies_on_change() {
        let viewports = ViewportState::new();
        let mut receiver = viewports.subscribe();
        assert!(receiver.borrow_and_update().is_none());
        let first: Arc<[InfoHash]> = Arc::from([hash(1)]);
        viewports.set(Some(Arc::clone(&first)));
        assert!(receiver.has_changed().expect("open channel"));
        let observed = receiver.borrow_and_update().clone();
        assert_eq!(observed.as_deref(), Some(&[hash(1)][..]));
        viewports.set(Some(Arc::clone(&first)));
        assert!(
            !receiver.has_changed().expect("open channel"),
            "same viewport does not wake the forwarder"
        );
        viewports.set(Some(Arc::from([hash(2)])));
        assert!(receiver.has_changed().expect("open channel"));
    }
}
