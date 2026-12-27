//! 500-torrent scale scenario: paused add, live list memory, restart with persisted state.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use librqbit::api::Api;
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerMode, ListenerOptions, Session,
    SessionOptions, SessionPersistenceConfig, create_torrent,
};
use serde_json::{Value, json};

use crate::util::{
    MIB, ManagedTorrentHandle, elapsed_ms, expect_added, fill_pattern, measure_lists, path_str,
    persistence_summary, reset_dir, sample_json, state_name, stop_session, wait_for_live,
    wait_until_initialized,
};

const TORRENT_COUNT: usize = 500;

fn scale_session_options(persist_dir: &Path) -> SessionOptions {
    SessionOptions {
        dht: None,
        disable_trackers: true,
        disable_local_service_discovery: true,
        fastresume: true,
        persistence: Some(SessionPersistenceConfig::Json {
            folder: Some(persist_dir.to_path_buf()),
        }),
        listen: Some(ListenerOptions {
            mode: ListenerMode::TcpOnly,
            listen_addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            enable_upnp_port_forwarding: false,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn state_counts(handles: &[ManagedTorrentHandle]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for handle in handles {
        let state = state_name(&handle.stats().state);
        *counts.entry(state.to_owned()).or_insert(0usize) += 1;
    }
    counts
}

pub async fn run_scale(workdir: &Path) -> Result<Value> {
    let wd = workdir.join("scale");
    reset_dir(&wd)?;
    let data_dir = wd.join("data");
    let persist_dir = wd.join("persist");
    std::fs::create_dir_all(&data_dir)?;
    std::fs::create_dir_all(&persist_dir)?;
    let data_str = path_str(&data_dir)?;

    let before_session = sample_json()?;

    let generate_started = Instant::now();
    let spawner = BlockingSpawner::new(2);
    let mut torrents: Vec<Bytes> = Vec::with_capacity(TORRENT_COUNT);
    for index in 0..TORRENT_COUNT {
        let name = format!("scale-{index:04}.bin");
        let path = data_dir.join(&name);
        let mut buf = vec![0u8; 1024];
        let seed = 1000u64.saturating_add(u64::try_from(index).unwrap_or(0));
        fill_pattern(seed, 0, &mut buf);
        std::fs::write(&path, &buf)
            .with_context(|| format!("failed writing {}", path.display()))?;
        let created = create_torrent(
            &path,
            CreateTorrentOptions {
                name: None,
                trackers: vec![],
                piece_length: Some(16 * 1024),
            },
            &spawner,
        )
        .await
        .with_context(|| format!("failed creating torrent for {name}"))?;
        torrents.push(
            created
                .as_bytes()
                .with_context(|| format!("serialize {name}"))?,
        );
    }
    let generate_ms = elapsed_ms(generate_started);

    // Session 1: add all 500 paused, then unpause.
    let session = Session::new_with_opts(data_dir.clone(), scale_session_options(&persist_dir))
        .await
        .context("scale session creation failed")?;
    let api = Api::new(session.clone(), None);

    let add_started = Instant::now();
    let mut handles: Vec<ManagedTorrentHandle> = Vec::with_capacity(TORRENT_COUNT);
    let mut original_ids: Vec<usize> = Vec::with_capacity(TORRENT_COUNT);
    for bytes in &torrents {
        let response = session
            .add_torrent(
                AddTorrent::from_bytes(bytes.clone()),
                Some(AddTorrentOptions {
                    paused: true,
                    output_folder: Some(data_str.clone()),
                    overwrite: true,
                    disable_trackers: true,
                    ..Default::default()
                }),
            )
            .await
            .context("paused add failed")?;
        let (id, handle) = expect_added(response)?;
        original_ids.push(id);
        handles.push(handle);
    }
    let add_paused_ms = elapsed_ms(add_started);

    let init_started = Instant::now();
    for (index, handle) in handles.iter().enumerate() {
        wait_until_initialized(
            handle,
            Duration::from_secs(60),
            &format!("scale paused init {index}"),
        )
        .await?;
    }
    let init_paused_ms = elapsed_ms(init_started);
    let paused_states = state_counts(&handles);
    ensure!(
        paused_states.len() == 1 && paused_states.contains_key("paused"),
        "not all torrents are paused after add: {paused_states:?}"
    );
    let mut paused_complete = 0usize;
    for handle in &handles {
        let stats = handle.stats();
        if stats.progress_bytes == 1024 && stats.total_bytes == 1024 {
            paused_complete = paused_complete.saturating_add(1);
        }
    }
    ensure!(
        paused_complete == TORRENT_COUNT,
        "only {paused_complete}/{TORRENT_COUNT} paused torrents found existing 1024-byte data"
    );

    let paused_lists = measure_lists(&api, 20)?;
    let paused_sample = sample_json()?;
    let paused_session_stats = serde_json::to_value(api.api_session_stats())?;

    // Pause -> live.
    let unpause_started = Instant::now();
    for (index, handle) in handles.iter().enumerate() {
        session
            .unpause(handle)
            .await
            .with_context(|| format!("unpause torrent {index} failed"))?;
    }
    let unpause_all_ms = elapsed_ms(unpause_started);
    for (index, handle) in handles.iter().enumerate() {
        wait_for_live(
            handle,
            Duration::from_secs(60),
            &format!("scale live {index}"),
        )
        .await?;
    }
    let all_live_ms = elapsed_ms(unpause_started);
    let live_states = state_counts(&handles);
    ensure!(
        live_states.len() == 1 && live_states.contains_key("live"),
        "not all torrents are live after unpause: {live_states:?}"
    );
    let mut live_complete = 0usize;
    for handle in &handles {
        let stats = handle.stats();
        if stats.progress_bytes == stats.total_bytes && stats.total_bytes == 1024 {
            live_complete = live_complete.saturating_add(1);
        }
    }
    ensure!(
        live_complete == TORRENT_COUNT,
        "only {live_complete}/{TORRENT_COUNT} live torrents have complete data"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    let live_lists = measure_lists(&api, 20)?;
    let live_sample = sample_json()?;
    let live_session_stats = serde_json::to_value(api.api_session_stats())?;

    let stop_started = Instant::now();
    session.stop().await;
    let stop_ms = elapsed_ms(stop_started);
    drop(handles);
    drop(api);
    drop(session);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let persisted = persistence_summary(&persist_dir)?;

    // Session 2: restart from persisted state.
    let restart_started = Instant::now();
    let session2 = Session::new_with_opts(data_dir.clone(), scale_session_options(&persist_dir))
        .await
        .context("scale restart session creation failed")?;
    let session_new_ms = elapsed_ms(restart_started);
    let api2 = Api::new(session2.clone(), None);
    let restored_immediately = api2.api_torrent_list().torrents.len();
    let mut restored: Vec<(usize, ManagedTorrentHandle)> =
        session2.with_torrents(|iter| iter.map(|(id, handle)| (id, handle.clone())).collect());
    restored.sort_by_key(|(id, _)| *id);
    let restore_count = restored.len();
    ensure!(
        restore_count == TORRENT_COUNT,
        "restored {restore_count} torrents, expected {TORRENT_COUNT}"
    );
    let restored_ids: Vec<usize> = restored.iter().map(|(id, _)| *id).collect();
    let ids_preserved = restored_ids == original_ids;

    let restore_ready_started = Instant::now();
    for (index, (_id, handle)) in restored.iter().enumerate() {
        wait_until_initialized(
            handle,
            Duration::from_secs(120),
            &format!("scale restore init {index}"),
        )
        .await?;
    }
    let restore_init_ms = elapsed_ms(restore_ready_started);
    let restore_live_started = Instant::now();
    for (index, (_id, handle)) in restored.iter().enumerate() {
        wait_for_live(
            handle,
            Duration::from_secs(60),
            &format!("scale restore live {index}"),
        )
        .await?;
    }
    let restore_live_ms = elapsed_ms(restore_live_started);
    let restored_states = state_counts(
        &restored
            .iter()
            .map(|(_id, handle)| handle.clone())
            .collect::<Vec<_>>(),
    );
    ensure!(
        restored_states.len() == 1 && restored_states.contains_key("live"),
        "not all restored torrents are live: {restored_states:?}"
    );
    let mut restored_complete = 0usize;
    for (_id, handle) in &restored {
        let stats = handle.stats();
        if stats.progress_bytes == stats.total_bytes && stats.total_bytes == 1024 {
            restored_complete = restored_complete.saturating_add(1);
        }
    }
    ensure!(
        restored_complete == TORRENT_COUNT,
        "only {restored_complete}/{TORRENT_COUNT} restored torrents have complete data"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    let restore_lists = measure_lists(&api2, 20)?;
    let restore_sample = sample_json()?;
    let restore_session_stats = serde_json::to_value(api2.api_session_stats())?;
    stop_session(&session2).await;
    drop(restored);
    drop(api2);
    drop(session2);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let persisted_after_restart = persistence_summary(&persist_dir)?;

    let baseline_ws = before_session
        .get("working_set_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let paused_ws = paused_sample
        .get("working_set_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let live_ws = live_sample
        .get("working_set_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let restore_ws = restore_sample
        .get("working_set_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let count_u64 = u64::try_from(TORRENT_COUNT).unwrap_or(1).max(1);
    let paused_delta_ws = paused_ws.saturating_sub(baseline_ws);
    let live_delta_ws = live_ws.saturating_sub(baseline_ws);
    let restore_delta_ws = restore_ws.saturating_sub(baseline_ws);

    Ok(json!({
        "librqbit_version": librqbit::version(),
        "torrent_count": TORRENT_COUNT,
        "file_size_bytes": 1024,
        "piece_length_bytes": 16 * 1024,
        "generate_ms": generate_ms,
        "add_paused_ms": add_paused_ms,
        "init_paused_ms": init_paused_ms,
        "unpause_all_ms": unpause_all_ms,
        "all_live_ms": all_live_ms,
        "stop_ms": stop_ms,
        "session_new_ms": session_new_ms,
        "restore_ready_ms": restore_init_ms,
        "restore_live_ms": restore_live_ms,
        "ids_preserved": ids_preserved,
        "restored_immediately": restored_immediately,
        "paused": {
            "states": paused_states,
            "complete_count": paused_complete,
            "list": paused_lists,
            "sample": paused_sample,
            "session_stats": paused_session_stats,
        },
        "live": {
            "states": live_states,
            "complete_count": live_complete,
            "list": live_lists,
            "sample": live_sample,
            "session_stats": live_session_stats,
        },
        "restart": {
            "states": restored_states,
            "complete_count": restored_complete,
            "restored_count": restore_count,
            "list": restore_lists,
            "sample": restore_sample,
            "session_stats": restore_session_stats,
        },
        "persisted_after_stop": persisted,
        "persisted_after_restart": persisted_after_restart,
        "memory_baseline_sample": before_session,
        "memory_deltas": {
            "paused_delta_bytes": paused_delta_ws,
            "paused_delta_mib": paused_delta_ws / MIB,
            "paused_bytes_per_torrent": paused_delta_ws / count_u64,
            "live_delta_bytes": live_delta_ws,
            "live_delta_mib": live_delta_ws / MIB,
            "live_bytes_per_torrent": live_delta_ws / count_u64,
            "live_delta_kib_per_torrent": live_delta_ws / count_u64 / 1024,
            "restore_delta_bytes": restore_delta_ws,
            "restore_delta_mib": restore_delta_ws / MIB,
            "restore_bytes_per_torrent": restore_delta_ws / count_u64,
            "restore_delta_kib_per_torrent": restore_delta_ws / count_u64 / 1024,
        },
    }))
}
