//! Loopback scenarios: add/magnet/pause/limits/selection/blocklist/IPv6/uTP/order/streaming.

use std::collections::HashSet;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use bytes::Bytes;
use librqbit::api::Api;
use librqbit::limits::LimitsConfig;
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    AddTorrent, AddTorrentOptions, ConnectionOptions, CreateTorrentOptions, ListenerMode, Magnet,
    Session, create_torrent,
};
use serde_json::{Value, json};
use tokio::io::AsyncSeekExt;

use crate::util::{
    KIB, MIB, ManagedTorrentHandle, TestServer, add_opts, announced, elapsed_ms, expect_added,
    expect_list_only, file_matches_pattern, local_session_options, nz, path_str, peer_conn_kinds,
    peer_count, peer_snapshot_value, peer_stats_all_value, read_exact_timeout, reset_dir,
    sha256_file, stop_session, torrent_list_count, wait_file_progress, wait_for_live,
    wait_for_paused, wait_progress_at_least, wait_until_completed, wait_until_initialized,
    write_pattern_file, zero_file_prefix,
};

struct LocalEnv {
    wd: PathBuf,
    seed_root: PathBuf,
    server: TestServer,
    seeder: Arc<Session>,
    seeder_addr: SocketAddr,
    multi: Bytes,
    limited: Bytes,
    stream: Bytes,
    rare: Bytes,
    limited_sha: String,
    rare_sha: String,
    multi_shas: Vec<(String, String)>,
}

fn list_only_files_value(resp: &librqbit::ListOnlyResponse) -> Vec<Value> {
    resp.info
        .iter_file_details()
        .enumerate()
        .map(|(index, details)| {
            json!({
                "index": index,
                "name": details.filename.to_string(),
                "len": details.len,
            })
        })
        .collect()
}

fn find_file_index(files: &[Value], name: &str) -> Result<usize> {
    for file in files {
        if file.get("name").and_then(Value::as_str) == Some(name) {
            return file
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|v| usize::try_from(v).ok())
                .context("file index missing");
        }
    }
    bail!("file {name} not found in list")
}

fn file_len(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

async fn create_download_session(
    output: &Path,
    listen_addr: SocketAddr,
    mode: ListenerMode,
) -> Result<Arc<Session>> {
    std::fs::create_dir_all(output)
        .with_context(|| format!("failed to create {}", output.display()))?;
    Session::new_with_opts(
        output.to_path_buf(),
        local_session_options(listen_addr, mode),
    )
    .await
    .context("session creation failed")
}

async fn seed_torrent(
    session: &Arc<Session>,
    bytes: Bytes,
    output_dir: &Path,
    label: &str,
) -> Result<ManagedTorrentHandle> {
    let options = AddTorrentOptions {
        output_folder: Some(path_str(output_dir)?),
        overwrite: true,
        disable_trackers: true,
        ..Default::default()
    };
    let response = session
        .add_torrent(AddTorrent::from_bytes(bytes), Some(options))
        .await
        .with_context(|| format!("{label}: add to seeder failed"))?;
    let (_id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(90), label).await?;
    wait_for_live(&handle, Duration::from_secs(10), label).await?;
    let stats = handle.stats();
    ensure!(
        stats.progress_bytes == stats.total_bytes,
        "{label}: seeder data incomplete: {}/{}",
        stats.progress_bytes,
        stats.total_bytes
    );
    Ok(handle)
}

pub async fn run_local(workdir: &Path) -> Result<Value> {
    let wd = workdir.join("local");
    reset_dir(&wd)?;
    let seed_root = wd.join("seed");
    let multi_src = seed_root.join("local-test");
    std::fs::create_dir_all(&multi_src)?;

    write_pattern_file(&multi_src.join("a.bin"), 2 * MIB, 101)?;
    write_pattern_file(&multi_src.join("b.bin"), 2 * MIB, 102)?;
    write_pattern_file(&multi_src.join("c.bin"), 2 * MIB, 103)?;
    write_pattern_file(&seed_root.join("limited.bin"), 3 * MIB, 110)?;
    write_pattern_file(&seed_root.join("stream.bin"), 48 * MIB, 120)?;
    write_pattern_file(&seed_root.join("rare.bin"), 24 * MIB, 130)?;

    let server = TestServer::start().await?;
    let spawner = BlockingSpawner::new(2);

    let multi_res = create_torrent(
        &multi_src,
        CreateTorrentOptions {
            name: None,
            trackers: vec![server.tracker_url("multi")],
            piece_length: Some(256 * 1024),
        },
        &spawner,
    )
    .await
    .context("create multi torrent")?;
    let multi = multi_res.as_bytes()?;

    let limited_res = create_torrent(
        &seed_root.join("limited.bin"),
        CreateTorrentOptions {
            name: None,
            trackers: vec![server.tracker_url("limited")],
            piece_length: Some(64 * 1024),
        },
        &spawner,
    )
    .await
    .context("create limited torrent")?;
    let limited = limited_res.as_bytes()?;

    let stream_res = create_torrent(
        &seed_root.join("stream.bin"),
        CreateTorrentOptions {
            name: None,
            trackers: vec![server.tracker_url("stream")],
            piece_length: Some(256 * 1024),
        },
        &spawner,
    )
    .await
    .context("create stream torrent")?;
    let stream = stream_res.as_bytes()?;

    let rare_res = create_torrent(
        &seed_root.join("rare.bin"),
        CreateTorrentOptions {
            name: None,
            trackers: vec![server.tracker_url("rare")],
            piece_length: Some(256 * 1024),
        },
        &spawner,
    )
    .await
    .context("create rare torrent")?;
    let rare = rare_res.as_bytes()?;

    std::fs::write(wd.join("multi.torrent"), multi.as_ref())?;
    std::fs::write(wd.join("limited.torrent"), limited.as_ref())?;
    std::fs::write(wd.join("stream.torrent"), stream.as_ref())?;
    std::fs::write(wd.join("rare.torrent"), rare.as_ref())?;
    server.set_file("/multi.torrent", multi.clone())?;
    server.set_file("/limited.torrent", limited.clone())?;
    server.set_file("/stream.torrent", stream.clone())?;
    server.set_file("/rare.torrent", rare.clone())?;

    let mut seeder_opts = local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    );
    seeder_opts.disable_trackers = true;
    let seeder = Session::new_with_opts(seed_root.clone(), seeder_opts)
        .await
        .context("seeder session creation failed")?;
    let seeder_addr = seeder
        .listen_addr()
        .context("seeder has no listen address")?;

    seed_torrent(&seeder, multi.clone(), &multi_src, "seed multi").await?;
    seed_torrent(&seeder, limited.clone(), &seed_root, "seed limited").await?;
    seed_torrent(&seeder, stream.clone(), &seed_root, "seed stream").await?;
    seed_torrent(&seeder, rare.clone(), &seed_root, "seed rare").await?;

    server.set_peers("/announce/multi", vec![seeder_addr])?;
    server.set_peers("/announce/limited", vec![seeder_addr])?;
    server.set_peers("/announce/stream", vec![seeder_addr])?;

    let mut multi_shas = Vec::new();
    for name in ["a.bin", "b.bin", "c.bin"] {
        multi_shas.push((name.to_owned(), sha256_file(&multi_src.join(name)).await?));
    }
    let limited_sha = sha256_file(&seed_root.join("limited.bin")).await?;
    let rare_sha = sha256_file(&seed_root.join("rare.bin")).await?;

    let env = LocalEnv {
        wd: wd.clone(),
        seed_root,
        server,
        seeder,
        seeder_addr,
        multi,
        limited,
        stream,
        rare,
        limited_sha,
        rare_sha,
        multi_shas,
    };

    let mut report = serde_json::Map::new();
    report.insert("librqbit_version".to_owned(), json!(librqbit::version()));
    report.insert(
        "seeder_listen_addr".to_owned(),
        json!(env.seeder_addr.to_string()),
    );

    let url_result = scenario_url(&env).await?;
    report.insert("url_add".to_owned(), url_result);
    let magnet_result = scenario_magnet(&env).await?;
    report.insert("magnet".to_owned(), magnet_result);
    let pause_result = scenario_pause_and_per_torrent_limit(&env).await?;
    report.insert("pause_resume_per_torrent_limit".to_owned(), pause_result);
    let global_result = scenario_global_rate_limit(&env).await?;
    report.insert("global_rate_limit".to_owned(), global_result);
    let selection_result = scenario_file_selection(&env).await?;
    report.insert("file_selection".to_owned(), selection_result);
    let blocklist_result = scenario_blocklist(&env).await?;
    report.insert("blocklist".to_owned(), blocklist_result);
    let bind_result = scenario_bind_device(&env).await?;
    report.insert("bind_device".to_owned(), bind_result);
    let ipv6_result = scenario_ipv6(&env).await?;
    report.insert("ipv6".to_owned(), ipv6_result);
    let utp_result = scenario_utp(&env).await?;
    report.insert("utp".to_owned(), utp_result);
    let order_result = scenario_piece_order(&env).await?;
    report.insert("piece_order_rare".to_owned(), order_result);
    let stream_result = scenario_streaming(&env).await?;
    report.insert("streaming".to_owned(), stream_result);
    let delete_result = scenario_delete(&env).await?;
    report.insert("delete".to_owned(), delete_result);

    report.insert(
        "tracker_announces".to_owned(),
        json!({
            "multi": announced(&env.server, "multi"),
            "limited": announced(&env.server, "limited"),
            "stream": announced(&env.server, "stream"),
            "rare": announced(&env.server, "rare"),
        }),
    );

    stop_session(&env.seeder).await;
    env.server.stop();
    Ok(Value::Object(report))
}

async fn scenario_url(env: &LocalEnv) -> Result<Value> {
    let out = env.wd.join("out-url");
    let session = create_download_session(
        &out,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    )
    .await?;
    let started = Instant::now();
    let response = session
        .add_torrent(
            AddTorrent::from_url(format!("{}/multi.torrent", env.server.base_url())),
            Some(add_opts(&out)?),
        )
        .await
        .context("URL add failed")?;
    let add_return_ms = elapsed_ms(started);
    let (id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(15), "url add").await?;
    wait_until_completed(&handle, Duration::from_secs(30), "url add").await?;
    let total_ms = elapsed_ms(started);

    let mut verified = true;
    let mut files = Vec::new();
    for (name, expected_sha) in &env.multi_shas {
        let path = out.join(name);
        let actual = sha256_file(&path).await?;
        let matched = &actual == expected_sha;
        verified = verified && matched;
        files.push(json!({
            "name": name,
            "sha256": actual,
            "matches_seed": matched,
        }));
    }
    let api = Api::new(session.clone(), None);
    let peer_stats = peer_snapshot_value(&api, id)?;
    let stats = crate::util::stats_summary(&handle.stats());
    let details = api
        .api_torrent_details(id.into())
        .map_err(|e| anyhow!("api_torrent_details failed: {e}"))
        .and_then(|d| serde_json::to_value(d).map_err(Into::into))?;
    let announces = announced(&env.server, "multi");
    stop_session(&session).await;
    Ok(json!({
        "add_return_ms": add_return_ms,
        "total_complete_ms": total_ms,
        "verified": verified,
        "files": files,
        "stats": stats,
        "peer_stats": peer_stats,
        "peer_count": peer_count(&peer_stats),
        "conn_kinds": peer_conn_kinds(&peer_stats),
        "announces": announces,
        "details": details,
    }))
}

async fn scenario_magnet(env: &LocalEnv) -> Result<Value> {
    let out = env.wd.join("out-magnet");
    let session = create_download_session(
        &out,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    )
    .await?;
    let info_hash = librqbit::torrent_from_bytes(env.limited.as_ref())
        .context("parse limited torrent")?
        .info_hash;
    let magnet =
        Magnet::from_id20(info_hash, vec![env.server.tracker_url("limited")], None).to_string();

    let preview_started = Instant::now();
    let preview_response = tokio::time::timeout(
        Duration::from_secs(20),
        session.add_torrent(
            AddTorrent::from_url(magnet.clone()),
            Some(AddTorrentOptions {
                list_only: true,
                initial_peers: Some(vec![env.seeder_addr]),
                force_tracker_interval: Some(Duration::from_secs(1)),
                ..Default::default()
            }),
        ),
    )
    .await
    .map_err(|_| anyhow!("magnet list_only preview timed out"))?
    .context("magnet list_only preview failed")?;
    let preview = expect_list_only(preview_response)?;
    let preview_ms = elapsed_ms(preview_started);
    let files = list_only_files_value(&preview);
    let seen_peers: Vec<String> = preview.seen_peers.iter().map(ToString::to_string).collect();
    let preview_value = json!({
        "ms": preview_ms,
        "info_hash": preview.info_hash.as_string(),
        "info_hash_matches": preview.info_hash == info_hash,
        "only_files": preview.only_files,
        "output_folder": preview.output_folder.to_string_lossy(),
        "files": files,
        "seen_peers": seen_peers,
        "torrent_bytes_len": preview.torrent_bytes.len(),
    });

    let full_started = Instant::now();
    let mut options = add_opts(&out)?;
    options.initial_peers = Some(vec![env.seeder_addr]);
    let response = session
        .add_torrent(AddTorrent::from_url(magnet.clone()), Some(options))
        .await
        .context("magnet add failed")?;
    let add_return_ms = elapsed_ms(full_started);
    let (id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(15), "magnet add").await?;
    wait_until_completed(&handle, Duration::from_secs(30), "magnet add").await?;
    let total_ms = elapsed_ms(full_started);
    let actual_sha = sha256_file(&out.join("limited.bin")).await?;
    let api = Api::new(session.clone(), None);
    let peer_stats = peer_snapshot_value(&api, id)?;
    let stats = crate::util::stats_summary(&handle.stats());
    stop_session(&session).await;
    Ok(json!({
        "magnet": magnet,
        "preview": preview_value,
        "full_add_return_ms": add_return_ms,
        "full_total_ms": total_ms,
        "sha256": actual_sha,
        "verified": actual_sha == env.limited_sha,
        "peer_stats": peer_stats,
        "peer_count": peer_count(&peer_stats),
        "conn_kinds": peer_conn_kinds(&peer_stats),
        "stats": stats,
    }))
}

async fn scenario_pause_and_per_torrent_limit(env: &LocalEnv) -> Result<Value> {
    let out = env.wd.join("out-pause");
    let session = create_download_session(
        &out,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    )
    .await?;
    let started = Instant::now();
    let mut options = add_opts(&out)?;
    let per_torrent_limit = 512 * 1024u32;
    options.ratelimits = LimitsConfig {
        download_bps: Some(nz(per_torrent_limit)?),
        upload_bps: None,
    };
    let response = session
        .add_torrent(AddTorrent::from_bytes(env.limited.clone()), Some(options))
        .await
        .context("pause scenario add failed")?;
    let (_id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(15), "pause scenario").await?;
    wait_for_live(&handle, Duration::from_secs(10), "pause scenario").await?;
    wait_progress_at_least(
        &handle,
        768 * KIB,
        Duration::from_secs(10),
        "pause scenario",
    )
    .await?;
    let pause_requested_at = elapsed_ms(started);
    let progress_at_pause_request = handle.stats().progress_bytes;
    session
        .pause(&handle)
        .await
        .context("session.pause failed")?;
    wait_for_paused(&handle, Duration::from_secs(5), "pause scenario").await?;
    let paused_progress_1 = handle.stats().progress_bytes;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let paused_progress_2 = handle.stats().progress_bytes;
    let pause_hold_ms = elapsed_ms(started).saturating_sub(pause_requested_at);
    stop_session(&session).await;

    // Re-run in a fresh session for resume timing so the paused session's cleanup
    // cannot contribute to the measurement.
    let out2 = env.wd.join("out-pause-resume");
    let session2 = create_download_session(
        &out2,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    )
    .await?;
    let started2 = Instant::now();
    let mut options2 = add_opts(&out2)?;
    options2.ratelimits = LimitsConfig {
        download_bps: Some(nz(per_torrent_limit)?),
        upload_bps: None,
    };
    let response2 = session2
        .add_torrent(AddTorrent::from_bytes(env.limited.clone()), Some(options2))
        .await?;
    let (id2, handle2) = expect_added(response2)?;
    wait_until_initialized(&handle2, Duration::from_secs(15), "resume scenario").await?;
    wait_for_live(&handle2, Duration::from_secs(10), "resume scenario").await?;
    wait_progress_at_least(
        &handle2,
        768 * KIB,
        Duration::from_secs(10),
        "resume scenario",
    )
    .await?;
    session2.pause(&handle2).await?;
    wait_for_paused(&handle2, Duration::from_secs(5), "resume scenario").await?;
    let resume_paused_progress_1 = handle2.stats().progress_bytes;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let resume_paused_progress_2 = handle2.stats().progress_bytes;
    let pause_end = Instant::now();
    session2.unpause(&handle2).await?;
    wait_for_live(&handle2, Duration::from_secs(10), "resume scenario").await?;
    let resumed_at = elapsed_ms(started2);
    wait_until_completed(&handle2, Duration::from_secs(30), "resume scenario").await?;
    let completed_at = elapsed_ms(started2);
    let resume_active_ms = completed_at.saturating_sub(resumed_at);
    let pause_hold_active_sleep = elapsed_ms(pause_end);
    let total_ms = elapsed_ms(started2);
    let actual_sha = sha256_file(&out2.join("limited.bin")).await?;
    let api = Api::new(session2.clone(), None);
    let peer_stats = peer_snapshot_value(&api, id2)?;
    let stats = crate::util::stats_summary(&handle2.stats());
    stop_session(&session2).await;
    Ok(json!({
        "per_torrent_download_bps": per_torrent_limit,
        "config": serde_json::to_value(session2.ratelimits.get_config())?,
        "paused_session": {
            "pause_requested_at_ms": pause_requested_at,
            "progress_at_pause_request": progress_at_pause_request,
            "paused_progress_1": paused_progress_1,
            "paused_progress_2": paused_progress_2,
            "frozen_while_paused": paused_progress_1 == paused_progress_2,
            "pause_hold_ms": pause_hold_ms,
        },
        "resume_session": {
            "paused_progress_1": resume_paused_progress_1,
            "paused_progress_2": resume_paused_progress_2,
            "frozen_while_paused": resume_paused_progress_1 == resume_paused_progress_2,
            "paused_sleep_ms": pause_hold_active_sleep,
            "resumed_at_ms": resumed_at,
            "completed_at_ms": completed_at,
            "active_after_resume_ms": resume_active_ms,
            "total_ms": total_ms,
            "stats": stats,
            "sha256": actual_sha,
            "verified": actual_sha == env.limited_sha,
            "peer_stats": peer_stats,
        },
    }))
}

async fn scenario_global_rate_limit(env: &LocalEnv) -> Result<Value> {
    let out = env.wd.join("out-global-limit");
    std::fs::create_dir_all(&out)?;
    let mut options = local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    );
    let initial_bps = 256 * 1024u32;
    let raised_bps = 1024 * 1024u32;
    options.ratelimits = LimitsConfig {
        download_bps: Some(nz(initial_bps)?),
        upload_bps: None,
    };
    let session = Session::new_with_opts(out.clone(), options)
        .await
        .context("global limit session creation failed")?;
    let initial_get = session.ratelimits.get_download_bps().map(|v| v.get());
    let started = Instant::now();
    let response = session
        .add_torrent(
            AddTorrent::from_bytes(env.limited.clone()),
            Some(add_opts(&out)?),
        )
        .await?;
    let (_id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(15), "global limit").await?;
    wait_for_live(&handle, Duration::from_secs(10), "global limit").await?;
    wait_progress_at_least(&handle, 384 * KIB, Duration::from_secs(15), "global limit").await?;
    let progress_before_change = handle.stats().progress_bytes;
    let change_at_ms = elapsed_ms(started);
    ensure!(
        progress_before_change < handle.stats().total_bytes,
        "download completed before the global limit could be changed"
    );
    session.ratelimits.set_download_bps(Some(nz(raised_bps)?));
    let raised_get = session.ratelimits.get_download_bps().map(|v| v.get());
    let raised_config = serde_json::to_value(session.ratelimits.get_config())?;
    wait_until_completed(&handle, Duration::from_secs(30), "global limit").await?;
    let completed_at_ms = elapsed_ms(started);
    session.ratelimits.set_download_bps(None);
    let cleared_get = session.ratelimits.get_download_bps().map(|v| v.get());
    let actual_sha = sha256_file(&out.join("limited.bin")).await?;
    let stats = crate::util::stats_summary(&handle.stats());
    stop_session(&session).await;
    Ok(json!({
        "initial_bps": initial_bps,
        "initial_get_bps": initial_get,
        "raised_bps": raised_bps,
        "raised_get_bps": raised_get,
        "raised_config": raised_config,
        "cleared_get_bps": cleared_get,
        "progress_before_change": progress_before_change,
        "change_at_ms": change_at_ms,
        "completed_at_ms": completed_at_ms,
        "post_change_ms": completed_at_ms.saturating_sub(change_at_ms),
        "sha256": actual_sha,
        "verified": actual_sha == env.limited_sha,
        "stats": stats,
    }))
}

async fn scenario_file_selection(env: &LocalEnv) -> Result<Value> {
    let out = env.wd.join("out-selection");
    let session = create_download_session(
        &out,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    )
    .await?;
    let preview_response = session
        .add_torrent(
            AddTorrent::from_bytes(env.multi.clone()),
            Some(AddTorrentOptions {
                list_only: true,
                ..Default::default()
            }),
        )
        .await
        .context("list_only preview failed")?;
    let preview = expect_list_only(preview_response)?;
    let files = list_only_files_value(&preview);
    let index_a = find_file_index(&files, "a.bin")?;
    let index_b = find_file_index(&files, "b.bin")?;
    let index_c = find_file_index(&files, "c.bin")?;
    ensure!(
        index_a != index_b && index_b != index_c && index_a != index_c,
        "file indices are not distinct"
    );

    let mut options = add_opts(&out)?;
    options.only_files = Some(vec![index_b]);
    let selected_started = Instant::now();
    let response = session
        .add_torrent(AddTorrent::from_bytes(env.multi.clone()), Some(options))
        .await
        .context("selective add failed")?;
    let (id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(15), "file selection").await?;
    wait_file_progress(
        &handle,
        index_b,
        2 * MIB,
        Duration::from_secs(20),
        "file selection initial",
    )
    .await?;
    let initial_ms = elapsed_ms(selected_started);
    // Let any trailing state settle before reading file progress.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let initial_stats = handle.stats();
    let a_exists_initial = out.join("a.bin").exists();
    let c_exists_initial = out.join("c.bin").exists();
    let initial_value = json!({
        "ms": initial_ms,
        "selected_index": index_b,
        "file_progress": initial_stats.file_progress,
        "progress_bytes": initial_stats.progress_bytes,
        "total_bytes": initial_stats.total_bytes,
        "finished": initial_stats.finished,
        "state": crate::util::state_name(&initial_stats.state),
        "only_files": handle.only_files(),
        "disk": {
            "a_size": file_len(&out.join("a.bin")),
            "b_size": file_len(&out.join("b.bin")),
            "c_size": file_len(&out.join("c.bin")),
            "a_exists": a_exists_initial,
            "c_exists": c_exists_initial,
        },
        "b_matches": file_matches_pattern(&out.join("b.bin"), 2 * MIB, 102)?,
    });

    let update_started = Instant::now();
    let new_selection: HashSet<usize> = HashSet::from([index_c]);
    session
        .update_only_files(&handle, &new_selection)
        .await
        .context("update_only_files failed")?;
    wait_file_progress(
        &handle,
        index_c,
        2 * MIB,
        Duration::from_secs(20),
        "file selection update",
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let update_ms = elapsed_ms(update_started);
    let updated_stats = handle.stats();
    let api = Api::new(session.clone(), None);
    let details = api
        .api_torrent_details(id.into())
        .map_err(|e| anyhow!("api_torrent_details failed: {e}"))
        .and_then(|d| serde_json::to_value(d).map_err(Into::into))?;
    let update_value = json!({
        "ms": update_ms,
        "new_selection": [index_c],
        "file_progress": updated_stats.file_progress,
        "progress_bytes": updated_stats.progress_bytes,
        "total_bytes": updated_stats.total_bytes,
        "finished": updated_stats.finished,
        "state": crate::util::state_name(&updated_stats.state),
        "only_files": handle.only_files(),
        "disk": {
            "a_size": file_len(&out.join("a.bin")),
            "b_size": file_len(&out.join("b.bin")),
            "c_size": file_len(&out.join("c.bin")),
        },
        "b_matches": file_matches_pattern(&out.join("b.bin"), 2 * MIB, 102)?,
        "c_matches": file_matches_pattern(&out.join("c.bin"), 2 * MIB, 103)?,
        "details": details,
        "torrent_count": torrent_list_count(&api),
    });
    stop_session(&session).await;
    Ok(json!({
        "list_only_files": files,
        "indices": {"a": index_a, "b": index_b, "c": index_c},
        "initial": initial_value,
        "after_update": update_value,
    }))
}

async fn scenario_blocklist(env: &LocalEnv) -> Result<Value> {
    let blocklist_path = env.wd.join("blocklist.txt");
    std::fs::write(
        &blocklist_path,
        "local-block:127.0.0.1-127.0.0.1\n# loopback test entry\n",
    )?;
    let file_url = reqwest::Url::from_file_path(&blocklist_path)
        .map_err(|_| anyhow!("failed to build file URL for blocklist"))?
        .to_string();
    let out = env.wd.join("out-blocked");
    std::fs::create_dir_all(&out)?;
    let mut options = local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    );
    options.blocklist_url = Some(file_url.clone());
    let session = Session::new_with_opts(out.clone(), options)
        .await
        .context("blocklist session creation failed")?;
    let entries = session.blocklist.len();
    let announces_before = announced(&env.server, "limited");
    let response = session
        .add_torrent(
            AddTorrent::from_bytes(env.limited.clone()),
            Some(add_opts(&out)?),
        )
        .await?;
    let (id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(15), "blocklist").await?;
    wait_for_live(&handle, Duration::from_secs(10), "blocklist").await?;
    tokio::time::sleep(Duration::from_millis(3500)).await;
    let stats = handle.stats();
    let announces_after = announced(&env.server, "limited");
    let api = Api::new(session.clone(), None);
    let peers = peer_snapshot_value(&api, id)
        .unwrap_or_else(|e| json!({"peers": {}, "error": e.to_string()}));
    stop_session(&session).await;
    Ok(json!({
        "blocklist_url": file_url,
        "blocklist_entries": entries,
        "announces_before": announces_before,
        "announces_after": announces_after,
        "tracker_still_contacted": announces_after > announces_before,
        "progress_bytes": stats.progress_bytes,
        "finished": stats.finished,
        "blocked": stats.progress_bytes == 0,
        "state": crate::util::state_name(&stats.state),
        "peer_stats": peers,
        "peer_count": peer_count(&peers),
    }))
}

async fn scenario_bind_device(env: &LocalEnv) -> Result<Value> {
    let bind_name = if cfg!(windows) { "Ethernet" } else { "lo" };
    let out = env.wd.join("out-bind");
    std::fs::create_dir_all(&out)?;
    let mut options = local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    );
    options.bind_device_name = Some(bind_name.to_owned());
    let result = Session::new_with_opts(out, options).await;
    let value = match result {
        Ok(session) => {
            stop_session(&session).await;
            json!({
                "bind_device_name": bind_name,
                "supported": true,
                "error": Value::Null,
            })
        }
        Err(error) => json!({
            "bind_device_name": bind_name,
            "supported": false,
            "error": format!("{error:#}"),
        }),
    };
    Ok(value)
}

fn dead_udp_peer_addr() -> Result<SocketAddr> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .context("failed to allocate dead UDP peer address")?;
    let addr = socket
        .local_addr()
        .context("dead UDP socket has no local address")?;
    drop(socket);
    Ok(addr)
}

async fn wait_completed_sampling_peers(
    api: &Api,
    id: usize,
    handle: &ManagedTorrentHandle,
    timeout: Duration,
    label: &str,
) -> Result<(u64, Vec<String>)> {
    let started = Instant::now();
    let mut kinds: Vec<String> = Vec::new();
    loop {
        if let Ok(snapshot) = peer_snapshot_value(api, id) {
            for kind in peer_conn_kinds(&snapshot) {
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
        }
        let stats = handle.stats();
        if stats.finished {
            return Ok((elapsed_ms(started), kinds));
        }
        if matches!(stats.state, librqbit::TorrentStatsState::Error) {
            bail!("{label}: torrent entered error state: {:?}", stats.error);
        }
        if started.elapsed() >= timeout {
            bail!(
                "{label}: timed out waiting for completion while sampling peers (state={}, progress={}/{})",
                crate::util::state_name(&stats.state),
                stats.progress_bytes,
                stats.total_bytes
            );
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn scenario_ipv6(env: &LocalEnv) -> Result<Value> {
    let v6_loopback = SocketAddr::from((Ipv6Addr::LOCALHOST, 0));
    let mut seeder_opts = local_session_options(v6_loopback, ListenerMode::TcpOnly);
    seeder_opts.disable_trackers = true;
    let seeder = Session::new_with_opts(env.seed_root.clone(), seeder_opts)
        .await
        .context("IPv6 seeder creation failed")?;
    let v6_addr = seeder
        .listen_addr()
        .context("IPv6 seeder has no listen address")?;
    let seed_outcome: Result<()> = async {
        seed_torrent(&seeder, env.limited.clone(), &env.seed_root, "ipv6 seed").await?;
        Ok(())
    }
    .await;
    if let Err(error) = seed_outcome {
        stop_session(&seeder).await;
        return Err(error);
    }

    let out = env.wd.join("out-ipv6");
    std::fs::create_dir_all(&out)?;
    let mut leecher_opts = local_session_options(v6_loopback, ListenerMode::TcpOnly);
    leecher_opts.disable_trackers = true;
    let leecher = Session::new_with_opts(out.clone(), leecher_opts)
        .await
        .context("IPv6 leecher creation failed")?;
    let probe: Result<Value> = async {
        let announces_before = announced(&env.server, "limited");
        let started = Instant::now();
        let mut options = add_opts(&out)?;
        options.disable_trackers = true;
        options.initial_peers = Some(vec![v6_addr]);
        let response = leecher
            .add_torrent(AddTorrent::from_bytes(env.limited.clone()), Some(options))
            .await
            .context("IPv6 add failed")?;
        let (id, handle) = expect_added(response)?;
        wait_until_initialized(&handle, Duration::from_secs(15), "ipv6").await?;
        let api = Api::new(leecher.clone(), None);
        let (complete_ms, conn_kinds_sampled) =
            wait_completed_sampling_peers(&api, id, &handle, Duration::from_secs(30), "ipv6")
                .await?;
        wait_until_completed(&handle, Duration::from_secs(5), "ipv6").await?;
        let total_ms = elapsed_ms(started);
        let announces_after = announced(&env.server, "limited");
        let actual_sha = sha256_file(&out.join("limited.bin")).await?;
        let peers = peer_snapshot_value(&api, id)?;
        let stats = crate::util::stats_summary(&handle.stats());
        Ok(json!({
            "seeder_listen_addr": v6_addr.to_string(),
            "leecher_listen_addr": leecher.listen_addr().map(|a| a.to_string()),
            "total_ms": total_ms,
            "complete_ms": complete_ms,
            "sha256": actual_sha,
            "verified": actual_sha == env.limited_sha,
            "conn_kinds_sampled": conn_kinds_sampled,
            "tracker_announces_during_test": announces_after.saturating_sub(announces_before),
            "peer_stats": peers,
            "peer_count": peer_count(&peers),
            "conn_kinds": peer_conn_kinds(&peers),
            "stats": stats,
        }))
    }
    .await;
    stop_session(&leecher).await;
    stop_session(&seeder).await;
    probe
}

async fn utp_live_probe(env: &LocalEnv) -> Result<Value> {
    let mut seeder_opts = local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::UtpOnly,
    );
    seeder_opts.disable_trackers = true;
    let seeder = Session::new_with_opts(env.seed_root.clone(), seeder_opts)
        .await
        .context("uTP live seeder creation failed")?;
    let probe: Result<Value> = async {
        let announces_before = announced(&env.server, "limited");
        let seeder_handle = seed_torrent(
            &seeder,
            env.limited.clone(),
            &env.seed_root,
            "utp live seed",
        )
        .await?;
        let seeder_addr = seeder
            .listen_addr()
            .context("uTP live seeder has no listen address")?;
        let out = env.wd.join("out-utp-live");
        std::fs::create_dir_all(&out)?;
        let mut leecher_opts = local_session_options(
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            ListenerMode::UtpOnly,
        );
        leecher_opts.disable_trackers = true;
        leecher_opts.connect = Some(ConnectionOptions {
            enable_tcp: false,
            ..Default::default()
        });
        let leecher = Session::new_with_opts(out.clone(), leecher_opts)
            .await
            .context("uTP live leecher creation failed")?;
        let run: Result<Value> = async {
            let started = Instant::now();
            let mut options = add_opts(&out)?;
            options.disable_trackers = true;
            options.initial_peers = Some(vec![seeder_addr]);
            let response = leecher
                .add_torrent(AddTorrent::from_bytes(env.limited.clone()), Some(options))
                .await
                .context("uTP live add failed")?;
            let (id, handle) = expect_added(response)?;
            wait_until_initialized(&handle, Duration::from_secs(15), "utp live").await?;
            let api = Api::new(leecher.clone(), None);
            let (complete_ms, conn_kinds_sampled) = wait_completed_sampling_peers(
                &api,
                id,
                &handle,
                Duration::from_secs(30),
                "utp live",
            )
            .await?;
            wait_until_completed(&handle, Duration::from_secs(5), "utp live").await?;
            let total_ms = elapsed_ms(started);
            let actual_sha = sha256_file(&out.join("limited.bin")).await?;
            let announces_after = announced(&env.server, "limited");
            let peers = peer_snapshot_value(&api, id)?;
            let stats = crate::util::stats_summary(&handle.stats());
            Ok(json!({
                "ok": true,
                "listener_mode": "UtpOnly",
                "enable_tcp": false,
                "seeder_listen_addr": seeder_addr.to_string(),
                "leecher_listen_addr": leecher.listen_addr().map(|a| a.to_string()),
                "total_ms": total_ms,
                "complete_ms": complete_ms,
                "sha256": actual_sha,
                "verified": actual_sha == env.limited_sha,
                "conn_kinds_sampled": conn_kinds_sampled,
                "seeder_uploaded_bytes": seeder_handle.stats().uploaded_bytes,
                "tracker_announces_during_test": announces_after.saturating_sub(announces_before),
                "peer_stats": peers,
                "peer_count": peer_count(&peers),
                "conn_kinds": peer_conn_kinds(&peers),
                "stats": stats,
            }))
        }
        .await;
        stop_session(&leecher).await;
        run
    }
    .await;
    stop_session(&seeder).await;
    probe
}

async fn utp_dead_peer_probe(
    env: &LocalEnv,
    label: &str,
    mode: ListenerMode,
    enable_tcp: bool,
    out_dir: &str,
) -> Result<Value> {
    let mut seeder_opts = local_session_options(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), mode);
    seeder_opts.disable_trackers = true;
    let seeder = Session::new_with_opts(env.seed_root.clone(), seeder_opts)
        .await
        .with_context(|| format!("{label}: seeder creation failed"))?;
    let probe: Result<Value> = async {
        let seeder_handle =
            seed_torrent(&seeder, env.limited.clone(), &env.seed_root, label).await?;
        let seeder_addr = seeder
            .listen_addr()
            .with_context(|| format!("{label}: seeder has no listen address"))?;
        let out = env.wd.join(out_dir);
        std::fs::create_dir_all(&out)?;
        let mut leecher_opts =
            local_session_options(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), mode);
        leecher_opts.connect = Some(ConnectionOptions {
            enable_tcp,
            ..Default::default()
        });
        let leecher = Session::new_with_opts(out.clone(), leecher_opts)
            .await
            .with_context(|| format!("{label}: leecher creation failed"))?;
        let leecher_addr = leecher.listen_addr();
        let run: Result<Value> = async {
            let dead_addr = dead_udp_peer_addr()?;
            ensure!(
                dead_addr != seeder_addr && Some(dead_addr) != leecher_addr,
                "{label}: dead peer address {dead_addr} collided with a live session address"
            );
            env.server
                .set_peers("/announce/limited", vec![dead_addr])?;
            let announces_at_start = announced(&env.server, "limited");
            let response = leecher
                .add_torrent(
                    AddTorrent::from_bytes(env.limited.clone()),
                    Some(add_opts(&out)?),
                )
                .await
                .with_context(|| format!("{label}: leecher add failed"))?;
            let (id, handle) = expect_added(response)?;
            wait_until_initialized(&handle, Duration::from_secs(15), label).await?;
            wait_for_live(&handle, Duration::from_secs(15), label).await?;
            let dead_phase_started = Instant::now();
            tokio::time::sleep(Duration::from_millis(2200)).await;
            let dead_phase_ms = elapsed_ms(dead_phase_started);
            let dead_stats = handle.stats();
            let api = Api::new(leecher.clone(), None);
            let dead_peers_live = peer_snapshot_value(&api, id)
                .unwrap_or_else(|e| json!({"peers": {}, "error": e.to_string()}));
            let dead_peers_all = peer_stats_all_value(&api, id)
                .unwrap_or_else(|e| json!({"peers": {}, "error": e.to_string()}));
            let announces_dead_phase = announced(&env.server, "limited");
            let dead_phase_state = crate::util::state_name(&dead_stats.state);
            let dead_phase_progress = dead_stats.progress_bytes;
            let dead_phase_total = dead_stats.total_bytes;
            let dead_phase_finished = dead_stats.finished;

            env.server
                .set_peers("/announce/limited", vec![seeder_addr])?;
            let live_phase_timeout_ms: u64 = 5000;
            let live_phase_started = Instant::now();
            let mut live_conn_kinds: Vec<String> = Vec::new();
            let mut completed = false;
            let mut live_phase_error = Value::Null;
            loop {
                if let Ok(snapshot) = peer_snapshot_value(&api, id) {
                    for kind in peer_conn_kinds(&snapshot) {
                        if !live_conn_kinds.contains(&kind) {
                            live_conn_kinds.push(kind);
                        }
                    }
                }
                let stats = handle.stats();
                if stats.finished {
                    completed = true;
                    break;
                }
                if matches!(stats.state, librqbit::TorrentStatsState::Error) {
                    live_phase_error =
                        json!(format!("torrent entered error state: {:?}", stats.error));
                    break;
                }
                if live_phase_started.elapsed() >= Duration::from_millis(live_phase_timeout_ms) {
                    live_phase_error = json!(format!(
                        "timed out after {} ms waiting for completion (state={}, progress={}/{})",
                        elapsed_ms(live_phase_started),
                        crate::util::state_name(&stats.state),
                        stats.progress_bytes,
                        stats.total_bytes
                    ));
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let live_phase_ms = elapsed_ms(live_phase_started);
            if completed {
                wait_until_completed(&handle, Duration::from_secs(5), label).await?;
            }
            let final_stats = handle.stats();
            let final_peers_live = peer_snapshot_value(&api, id)
                .unwrap_or_else(|e| json!({"peers": {}, "error": e.to_string()}));
            let final_peers_all = peer_stats_all_value(&api, id)
                .unwrap_or_else(|e| json!({"peers": {}, "error": e.to_string()}));
            let actual_sha = if completed {
                Some(sha256_file(&out.join("limited.bin")).await?)
            } else {
                None
            };
            let verified = actual_sha.as_deref() == Some(env.limited_sha.as_str());
            let seeder_uploaded_bytes = seeder_handle.stats().uploaded_bytes;
            Ok(json!({
                "ok": true,
                "listener_mode": format!("{mode:?}"),
                "enable_tcp": enable_tcp,
                "dead_peer_addr": dead_addr.to_string(),
                "seeder_listen_addr": seeder_addr.to_string(),
                "leecher_listen_addr": leecher_addr.map(|a| a.to_string()),
                "announces_at_start": announces_at_start,
                "announces_dead_phase": announces_dead_phase,
                "announces_dead_phase_delta": announces_dead_phase.saturating_sub(announces_at_start),
                "dead_phase_ms": dead_phase_ms,
                "dead_phase_state": dead_phase_state,
                "dead_phase_progress_bytes": dead_phase_progress,
                "dead_phase_total_bytes": dead_phase_total,
                "dead_phase_finished": dead_phase_finished,
                "dead_phase_peer_stats_live": dead_peers_live,
                "dead_phase_peer_stats_all": dead_peers_all,
                "live_phase_timeout_ms": live_phase_timeout_ms,
                "live_phase_ms": live_phase_ms,
                "live_phase_error": live_phase_error,
                "completed": completed,
                "final_progress_bytes": final_stats.progress_bytes,
                "final_total_bytes": final_stats.total_bytes,
                "sha256": actual_sha,
                "verified": verified,
                "conn_kinds_sampled": live_conn_kinds,
                "seeder_uploaded_bytes": seeder_uploaded_bytes,
                "final_stats": crate::util::stats_summary(&final_stats),
                "final_peer_stats_live": final_peers_live,
                "final_peer_stats_all": final_peers_all,
            }))
        }
        .await;
        stop_session(&leecher).await;
        run
    }
    .await;
    stop_session(&seeder).await;
    env.server
        .set_peers("/announce/limited", vec![env.seeder_addr])?;
    probe
}

async fn scenario_utp(env: &LocalEnv) -> Result<Value> {
    let probe_value = |result: Result<Value>| match result {
        Ok(value) => value,
        Err(error) => json!({
            "ok": false,
            "error": format!("{error:#}"),
        }),
    };
    let live = probe_value(utp_live_probe(env).await);
    let dead_only = probe_value(
        utp_dead_peer_probe(
            env,
            "utp dead peer (utp-only)",
            ListenerMode::UtpOnly,
            false,
            "out-utp-dead-only",
        )
        .await,
    );
    let fallback = probe_value(
        utp_dead_peer_probe(
            env,
            "utp dead peer (tcp+utp fallback)",
            ListenerMode::TcpAndUtp,
            true,
            "out-utp-dead-fallback",
        )
        .await,
    );
    Ok(json!({
        "live_utp_only": live,
        "dead_peer_kills_utp_only": dead_only,
        "dead_peer_with_tcp_fallback": fallback,
    }))
}

async fn scenario_piece_order(env: &LocalEnv) -> Result<Value> {
    let half = 12 * MIB;
    let partial_dir = env.wd.join("rare-partial");
    reset_dir(&partial_dir)?;
    let partial_file = partial_dir.join("rare.bin");
    std::fs::copy(env.seed_root.join("rare.bin"), &partial_file)
        .context("copy rare seed for partial seeder")?;
    zero_file_prefix(&partial_file, half)?;

    let mut partial_opts = local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    );
    partial_opts.disable_trackers = true;
    let partial = Session::new_with_opts(partial_dir.clone(), partial_opts)
        .await
        .context("partial seeder creation failed")?;
    let probe: Result<Value> = async {
        let partial_addr = partial
            .listen_addr()
            .context("partial seeder has no address")?;
        let add_response = partial
            .add_torrent(
                AddTorrent::from_bytes(env.rare.clone()),
                Some(AddTorrentOptions {
                    output_folder: Some(path_str(&partial_dir)?),
                    overwrite: true,
                    disable_trackers: true,
                    ..Default::default()
                }),
            )
            .await
            .context("partial seeder add failed")?;
        let (_partial_id, partial_handle) = expect_added(add_response)?;
        wait_until_initialized(&partial_handle, Duration::from_secs(30), "partial seeder").await?;
        wait_for_live(&partial_handle, Duration::from_secs(10), "partial seeder").await?;
        let partial_stats = partial_handle.stats();
        ensure!(
            partial_stats.progress_bytes == half,
            "partial seeder has unexpected progress {}/{} (expected {half})",
            partial_stats.progress_bytes,
            partial_stats.total_bytes
        );

        env.server
            .set_peers("/announce/rare", vec![env.seeder_addr, partial_addr])?;

        let out = env.wd.join("out-rare");
        std::fs::create_dir_all(&out)?;
        let mut leecher_opts = local_session_options(
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            ListenerMode::TcpOnly,
        );
        let limit_bps = 2 * 1024 * 1024u32;
        leecher_opts.ratelimits = LimitsConfig {
            download_bps: Some(nz(limit_bps)?),
            upload_bps: None,
        };
        let leecher = Session::new_with_opts(out.clone(), leecher_opts)
            .await
            .context("rare leecher creation failed")?;
        let run: Result<Value> = async {
            let started = Instant::now();
            let response = leecher
                .add_torrent(
                    AddTorrent::from_bytes(env.rare.clone()),
                    Some(add_opts(&out)?),
                )
                .await
                .context("rare add failed")?;
            let (id, handle) = expect_added(response)?;
            wait_until_initialized(&handle, Duration::from_secs(15), "rare").await?;
            wait_for_live(&handle, Duration::from_secs(10), "rare").await?;
            let api = Api::new(leecher.clone(), None);
            let mut arrivals: Vec<Option<u64>> = Vec::new();
            let mut total_pieces: u32 = 0;
            let mut samples_with_arrivals: u32 = 0;
            let mut max_new_pieces_in_sample: usize = 0;
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                let mut new_in_sample = 0usize;
                if let Ok((bits, pieces)) = api.api_dump_haves(id.into()) {
                    total_pieces = pieces;
                    let expected_len = usize::try_from(pieces).context("piece count overflow")?;
                    if arrivals.len() != expected_len {
                        arrivals = vec![None; expected_len];
                    }
                    let now = elapsed_ms(started);
                    for piece in bits.iter_ones() {
                        if let Some(slot) = arrivals.get_mut(piece)
                            && slot.is_none()
                        {
                            *slot = Some(now);
                            new_in_sample = new_in_sample.saturating_add(1);
                        }
                    }
                }
                if new_in_sample > 0 {
                    samples_with_arrivals = samples_with_arrivals.saturating_add(1);
                    if new_in_sample > max_new_pieces_in_sample {
                        max_new_pieces_in_sample = new_in_sample;
                    }
                }
                let stats = handle.stats();
                if stats.finished {
                    break;
                }
                if matches!(stats.state, librqbit::TorrentStatsState::Error) {
                    bail!("rare download error: {:?}", stats.error);
                }
                if Instant::now() >= deadline {
                    bail!(
                        "rare download timed out at {}/{} bytes",
                        stats.progress_bytes,
                        stats.total_bytes
                    );
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let total_ms = elapsed_ms(started);
            let piece_count = usize::try_from(total_pieces).context("piece count overflow")?;
            let tail_index = piece_count.checked_sub(1).context("no pieces")?;
            let half_index = piece_count / 2;
            let piece_ms = |index: usize| -> Option<u64> {
                arrivals.get(index).copied().flatten()
            };
            let tail_ms = piece_ms(tail_index).context("tail piece never observed")?;
            let mut order: Vec<(u64, usize)> = arrivals
                .iter()
                .enumerate()
                .filter_map(|(index, arrival)| arrival.map(|ms| (ms, index)))
                .collect();
            order.sort_by_key(|(ms, index)| (*ms, *index));
            let arrival_order: Vec<usize> = order.iter().map(|(_, index)| *index).collect();
            let tail_rank = order
                .iter()
                .position(|(_, index)| *index == tail_index)
                .map(|position| position.saturating_add(1))
                .unwrap_or(0);
            let tail_key = (tail_ms, tail_index);
            let pieces_with_earlier_order = order
                .iter()
                .filter(|(ms, index)| (*ms, *index) < tail_key)
                .count();
            let first_lower_ms = order
                .iter()
                .find(|(_, index)| *index < half_index)
                .map(|(ms, _)| *ms);
            let first_upper_ms = order
                .iter()
                .find(|(_, index)| *index >= half_index)
                .map(|(ms, _)| *ms);
            let lower_before_any_upper = order
                .iter()
                .take_while(|(_, index)| *index < half_index)
                .count();
            let lower_present = arrivals
                .iter()
                .take(half_index)
                .filter(|arrival| arrival.is_some())
                .count();
            let upper_present = arrivals
                .iter()
                .skip(half_index)
                .filter(|arrival| arrival.is_some())
                .count();
            let last_lower_key = order
                .iter()
                .filter(|(_, index)| *index < half_index)
                .max()
                .copied();
            let max_lower_ms = last_lower_key.map(|(ms, _)| ms);
            let upper_before_lower_complete = match last_lower_key {
                Some(key) => order
                    .iter()
                    .filter(|(_, index)| *index >= half_index)
                    .filter(|pair| **pair < key)
                    .count(),
                None => 0,
            };
            let first_twenty: Vec<usize> = arrival_order.iter().take(20).copied().collect();
            let actual_sha = sha256_file(&out.join("rare.bin")).await?;
            let peers = peer_snapshot_value(&api, id)?;
            let stats = crate::util::stats_summary(&handle.stats());
            Ok(json!({
                "limit_bps": limit_bps,
                "total_pieces": total_pieces,
                "half_index": half_index,
                "tail_piece": tail_index,
                "total_ms": total_ms,
                "partial_seeder_progress_bytes": partial_stats.progress_bytes,
                "partial_seeder_total_bytes": partial_stats.total_bytes,
                "samples_with_arrivals": samples_with_arrivals,
                "max_new_pieces_in_sample": max_new_pieces_in_sample,
                "first_20_pieces_in_arrival_order": first_twenty,
                "arrival_order": arrival_order,
                "piece_0_ms": piece_ms(0),
                "first_lower_half_piece_ms": first_lower_ms,
                "first_upper_half_piece_ms": first_upper_ms,
                "piece_half_ms": piece_ms(half_index),
                "max_lower_half_ms": max_lower_ms,
                "tail_ms": tail_ms,
                "tail_rank": tail_rank,
                "pieces_with_earlier_order_than_tail": pieces_with_earlier_order,
                "lower_half_pieces": half_index,
                "upper_half_pieces": piece_count.saturating_sub(half_index),
                "lower_half_present": lower_present,
                "upper_half_present": upper_present,
                "lower_half_pieces_before_any_upper": lower_before_any_upper,
                "upper_half_pieces_before_lower_half_complete": upper_before_lower_complete,
                "rarest_first_metric": "upper_half_pieces_before_lower_half_complete == 0 (upper/common half has 2 seeders, lower/rare half has 1 seeder)",
                "rarest_first_observed": upper_before_lower_complete == 0,
                "sha256": actual_sha,
                "verified": actual_sha == env.rare_sha,
                "peer_stats": peers,
                "peer_count": peer_count(&peers),
                "stats": stats,
            }))
        }
        .await;
        stop_session(&leecher).await;
        run
    }
    .await;
    stop_session(&partial).await;
    probe
}

fn arrivals_snapshot(arrivals: &Arc<Mutex<Vec<Option<u64>>>>) -> Result<Vec<Option<u64>>> {
    let guard = arrivals
        .lock()
        .map_err(|_| anyhow!("arrival monitor lock poisoned"))?;
    Ok(guard.clone())
}

async fn scenario_streaming(env: &LocalEnv) -> Result<Value> {
    let out = env.wd.join("out-stream");
    std::fs::create_dir_all(&out)?;
    let mut options = local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    );
    let limit_bps = 2 * 1024 * 1024u32;
    options.ratelimits = LimitsConfig {
        download_bps: Some(nz(limit_bps)?),
        upload_bps: None,
    };
    let session = Session::new_with_opts(out.clone(), options)
        .await
        .context("stream session creation failed")?;
    let probe: Result<Value> = async {
        let mut add_options = add_opts(&out)?;
        add_options.paused = true;
        let response = session
            .add_torrent(AddTorrent::from_bytes(env.stream.clone()), Some(add_options))
            .await
            .context("stream torrent add failed")?;
        let (id, handle) = expect_added(response)?;
        wait_until_initialized(&handle, Duration::from_secs(15), "stream").await?;
        // Register the stream while paused so the initial piece requests follow
        // the stream window (pieces 0..127) instead of the default first/last
        // piece order.
        let mut stream = handle
            .clone()
            .stream(0)
            .await
            .context("engine stream() failed")?;
        let api = Api::new(session.clone(), None);
        let arrivals: Arc<Mutex<Vec<Option<u64>>>> = Arc::new(Mutex::new(Vec::new()));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let monitor_origin = Instant::now();
        let monitor_api = api.clone();
        let monitor_arrivals = arrivals.clone();
        let monitor_stop = stop_flag.clone();
        let monitor = tokio::spawn(async move {
            loop {
                if monitor_stop.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok((bits, pieces)) = monitor_api.api_dump_haves(id.into()) {
                    let now = elapsed_ms(monitor_origin);
                    if let Ok(mut guard) = monitor_arrivals.lock() {
                        let expected_len = usize::try_from(pieces).unwrap_or(usize::MAX);
                        if guard.len() != expected_len {
                            *guard = vec![None; expected_len];
                        }
                        for piece in bits.iter_ones() {
                            if let Some(slot) = guard.get_mut(piece)
                                && slot.is_none()
                            {
                                *slot = Some(now);
                            }
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });

        let body: Result<Value> = async {
            session
                .unpause(&handle)
                .await
                .context("stream unpause failed")?;
            wait_for_live(&handle, Duration::from_secs(10), "stream").await?;
            let stream_started = Instant::now();
            let mut chunk = vec![0u8; 64 * 1024];
            let mut expected = vec![0u8; 64 * 1024];
            read_exact_timeout(
                &mut stream,
                &mut chunk,
                Duration::from_secs(20),
                "stream first chunk",
            )
            .await?;
            let ttfb_ms = elapsed_ms(stream_started);
            crate::util::fill_pattern(120, 0, &mut expected);
            ensure!(chunk == expected, "first streamed chunk does not match seed data");

            let mut read_total = u64::try_from(chunk.len()).context("chunk len overflow")?;
            while read_total < 4 * MIB {
                read_exact_timeout(
                    &mut stream,
                    &mut chunk,
                    Duration::from_secs(15),
                    "stream read-ahead",
                )
                .await?;
                crate::util::fill_pattern(120, read_total, &mut expected);
                ensure!(
                    chunk == expected,
                    "streamed chunk at offset {read_total} does not match seed data"
                );
                read_total = read_total.saturating_add(
                    u64::try_from(chunk.len()).context("chunk len overflow")?,
                );
            }
            let read_4mib_ms = elapsed_ms(stream_started);
            let snapshot_4mib = arrivals_snapshot(&arrivals)?;
            let total_pieces = snapshot_4mib.len();
            let tail_index = total_pieces
                .checked_sub(1)
                .context("expected at least one piece")?;
            let pieces_have_at_4mib = snapshot_4mib.iter().filter(|v| v.is_some()).count();
            let tail_have_at_4mib = snapshot_4mib
                .get(tail_index)
                .copied()
                .flatten()
                .is_some();
            let snapshot_before_seek = arrivals_snapshot(&arrivals)?;
            let mut initial_arrivals: Vec<(u64, usize)> = snapshot_before_seek
                .iter()
                .enumerate()
                .filter_map(|(index, arrival)| arrival.map(|ms| (ms, index)))
                .collect();
            initial_arrivals.sort_by_key(|(ms, index)| (*ms, *index));
            let initial_first_20: Vec<usize> = initial_arrivals
                .iter()
                .take(20)
                .map(|(_, index)| *index)
                .collect();
            let pieces_have_at_seek_start = snapshot_before_seek.iter().filter(|v| v.is_some()).count();
            let seek_started_at_monitor_ms = elapsed_ms(monitor_origin);
            let seek_offset = 40 * MIB;
            stream
                .seek(std::io::SeekFrom::Start(seek_offset))
                .await
                .context("stream seek failed")?;
            let seek_read_started = Instant::now();
            let mut seek_ttfb_ms: Option<u64> = None;
            let mut seek_read = 0u64;
            while seek_read < MIB {
                read_exact_timeout(
                    &mut stream,
                    &mut chunk,
                    Duration::from_secs(25),
                    "stream seek read",
                )
                .await?;
                if seek_ttfb_ms.is_none() {
                    seek_ttfb_ms = Some(elapsed_ms(seek_read_started));
                }
                crate::util::fill_pattern(120, seek_offset + seek_read, &mut expected);
                ensure!(
                    chunk == expected,
                    "seeked streamed chunk at offset {} does not match seed data",
                    seek_offset + seek_read
                );
                seek_read = seek_read
                    .saturating_add(u64::try_from(chunk.len()).context("chunk len overflow")?);
            }
            let seek_read_ms = elapsed_ms(seek_read_started);

            let tail_deadline = Instant::now() + Duration::from_secs(20);
            let final_snapshot = loop {
                let snapshot = arrivals_snapshot(&arrivals)?;
                if snapshot.get(tail_index).copied().flatten().is_some() {
                    break snapshot;
                }
                if Instant::now() >= tail_deadline {
                    bail!(
                        "tail piece {tail_index} did not arrive within 20s after seek; have {}/{} pieces",
                        snapshot.iter().filter(|v| v.is_some()).count(),
                        snapshot.len()
                    );
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            };
            let tail_ms = final_snapshot
                .get(tail_index)
                .copied()
                .flatten()
                .context("tail piece missing in final snapshot")?;
            let tail_after_seek_ms = tail_ms.saturating_sub(seek_started_at_monitor_ms);
            let piece_len = 256 * 1024u64;
            let window_start = usize::try_from(seek_offset / piece_len).unwrap_or(0);
            let window_expected = tail_index.saturating_sub(window_start).saturating_add(1);
            let mut window_arrivals: Vec<(u64, usize)> = Vec::new();
            let mut pre_window_present = 0usize;
            let mut pre_window_arrivals_after_seek = 0usize;
            let mut low_present = 0usize;
            let mut window_present_before_seek = 0usize;
            for (index, arrival) in final_snapshot.iter().enumerate() {
                let Some(ms) = arrival else { continue };
                if index >= window_start && index <= tail_index {
                    window_arrivals.push((*ms, index));
                    if *ms < seek_started_at_monitor_ms {
                        window_present_before_seek = window_present_before_seek.saturating_add(1);
                    }
                } else if index >= 128 && index < window_start {
                    pre_window_present = pre_window_present.saturating_add(1);
                    if *ms >= seek_started_at_monitor_ms {
                        pre_window_arrivals_after_seek =
                            pre_window_arrivals_after_seek.saturating_add(1);
                    }
                } else if index < 128 {
                    low_present = low_present.saturating_add(1);
                }
            }
            window_arrivals.sort_by_key(|(ms, index)| (*ms, *index));
            let window_arrival_order: Vec<usize> =
                window_arrivals.iter().map(|(_, index)| *index).collect();
            let window_pieces_present = window_arrivals.len();
            let window_other_present = window_arrival_order
                .iter()
                .filter(|index| **index != tail_index)
                .count();
            let window_other_ordered_before_tail = window_arrival_order
                .iter()
                .take_while(|index| **index != tail_index)
                .count();
            let tail_window_rank = window_arrival_order
                .iter()
                .position(|index| *index == tail_index)
                .map(|position| position.saturating_add(1))
                .unwrap_or(0);
            let head_ms = final_snapshot.get(window_start).copied().flatten();
            let head_after_seek_ms = head_ms.map(|ms| ms.saturating_sub(seek_started_at_monitor_ms));
            let total_have_at_tail = final_snapshot.iter().filter(|v| v.is_some()).count();
            Ok(json!({
                "limit_bps": limit_bps,
                "stream_registered_while_paused": true,
                "ttfb_ms": ttfb_ms,
                "read_4mib_ms": read_4mib_ms,
                "offset_0_4mib_verified": true,
                "seek_offset": seek_offset,
                "seek_started_at_monitor_ms": seek_started_at_monitor_ms,
                "seek_ttfb_ms": seek_ttfb_ms,
                "seek_read_bytes": seek_read,
                "seek_read_ms": seek_read_ms,
                "seek_verified": true,
                "window_start_piece": window_start,
                "window_end_piece": tail_index,
                "window_expected_pieces": window_expected,
                "total_pieces": total_pieces,
                "pieces_have_at_4mib": pieces_have_at_4mib,
                "pieces_have_at_seek_start": pieces_have_at_seek_start,
                "initial_first_20_pieces_in_arrival_order": initial_first_20,
                "tail_piece_have_at_4mib": tail_have_at_4mib,
                "tail_piece": tail_index,
                "tail_arrival_ms_after_monitor_start": tail_ms,
                "tail_arrival_ms_after_seek": tail_after_seek_ms,
                "window_pieces_present_at_tail": window_pieces_present,
                "window_present_before_seek": window_present_before_seek,
                "window_other_pieces": window_expected.saturating_sub(1),
                "window_other_pieces_present_at_tail": window_other_present,
                "window_other_pieces_ordered_before_tail": window_other_ordered_before_tail,
                "window_tail_rank": tail_window_rank,
                "window_tail_prioritized_before_window_others": window_other_ordered_before_tail < window_expected.saturating_sub(1),
                "window_head_piece": window_start,
                "window_head_arrival_ms_after_seek": head_after_seek_ms,
                "window_arrival_order_after_seek": window_arrival_order,
                "pre_window_pieces_128_159_present_at_tail": pre_window_present,
                "pre_window_pieces_128_159_arrivals_after_seek": pre_window_arrivals_after_seek,
                "low_pieces_0_127_present_at_tail": low_present,
                "pieces_have_at_tail_arrival": total_have_at_tail,
            }))
        }
        .await;
        stop_flag.store(true, Ordering::Relaxed);
        let join_result = monitor.await;
        if let Err(error) = join_result {
            tracing::warn!(%error, "stream arrival monitor join failed");
        }
        body
    }
    .await;
    stop_session(&session).await;
    probe
}

async fn scenario_delete(env: &LocalEnv) -> Result<Value> {
    let out = env.wd.join("out-delete");
    let session = create_download_session(
        &out,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    )
    .await?;
    let response = session
        .add_torrent(
            AddTorrent::from_bytes(env.limited.clone()),
            Some(add_opts(&out)?),
        )
        .await
        .context("delete scenario add failed")?;
    let (id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(15), "delete scenario").await?;
    wait_until_completed(&handle, Duration::from_secs(20), "delete scenario").await?;
    let file = out.join("limited.bin");
    let exists_before = file.exists();
    session
        .delete(id.into(), false)
        .await
        .context("delete(false) failed")?;
    let count_after_keep = torrent_list_count(&Api::new(session.clone(), None));
    let exists_after_keep = file.exists();

    let readd_response = session
        .add_torrent(
            AddTorrent::from_bytes(env.limited.clone()),
            Some(add_opts(&out)?),
        )
        .await
        .context("delete scenario re-add failed")?;
    let (id2, handle2) = expect_added(readd_response)?;
    wait_until_initialized(&handle2, Duration::from_secs(15), "delete scenario re-add").await?;
    wait_until_completed(&handle2, Duration::from_secs(20), "delete scenario re-add").await?;
    session
        .delete(id2.into(), true)
        .await
        .context("delete(true) failed")?;
    let count_after_remove = torrent_list_count(&Api::new(session.clone(), None));
    let exists_after_remove = file.exists();
    stop_session(&session).await;
    Ok(json!({
        "exists_before": exists_before,
        "count_after_delete_keep_files": count_after_keep,
        "exists_after_delete_keep_files": exists_after_keep,
        "count_after_delete_with_files": count_after_remove,
        "exists_after_delete_with_files": exists_after_remove,
    }))
}
