//! Forced-kill and restart scenarios.
//!
//! Part A: a completed 512 MiB seed, replayed across forced kills with and without
//! fastresume to compare startup I/O (no full re-hash with persisted bitfield).
//! Part B: a fresh leecher downloading at a throttled rate, killed mid-download,
//! then restarted from persisted state; compare startup I/O and verify final data.

use std::io::Write as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use bytes::Bytes;
use librqbit::limits::LimitsConfig;
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerMode, Session, SessionOptions,
    SessionPersistenceConfig, create_torrent,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout};

use crate::util::{
    MIB, ManagedTorrentHandle, TestServer, elapsed_ms, expect_added, local_session_options, nz,
    path_str, persistence_summary, process_sample, reset_dir, sample_json, sha256_file, state_name,
    stats_summary, wait_for_live, wait_until_completed, wait_until_initialized, write_pattern_file,
};

const PART_A_SIZE: u64 = 512 * MIB;
const PART_B_SIZE: u64 = 512 * MIB;
const PIECE_LEN: u32 = 64 * 1024;
const PIECE_LEN_U64: u64 = 64 * 1024;
const PART_B_LIMIT_BPS: u32 = 8 * 1024 * 1024;
const PART_B_KILL_THRESHOLD: u64 = 40 * MIB;

fn emit_event(value: &Value) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "EVENT {}", serde_json::to_string(value)?)?;
    stdout.flush()?;
    Ok(())
}

fn child_session_options(persist_dir: &Path, fastresume: bool) -> SessionOptions {
    SessionOptions {
        dht: None,
        disable_trackers: false,
        disable_local_service_discovery: true,
        fastresume,
        persistence: Some(SessionPersistenceConfig::Json {
            folder: Some(persist_dir.to_path_buf()),
        }),
        listen: Some(librqbit::ListenerOptions {
            mode: ListenerMode::TcpOnly,
            listen_addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            enable_upnp_port_forwarding: false,
            ..Default::default()
        }),
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// Child processes
// ---------------------------------------------------------------------------

pub async fn child_check(
    torrent_path: &Path,
    data_dir: &Path,
    persist_dir: &Path,
    fastresume: bool,
    hold_ms: u64,
) -> Result<()> {
    let torrent_bytes = std::fs::read(torrent_path)
        .with_context(|| format!("failed to read {}", torrent_path.display()))?;
    let before = process_sample()?;
    let started = Instant::now();
    let session = Session::new_with_opts(
        data_dir.to_path_buf(),
        child_session_options(persist_dir, fastresume),
    )
    .await
    .context("child-check session creation failed")?;
    let session_new_ms = elapsed_ms(started);
    let after_session = process_sample()?;

    let restored: Option<(usize, ManagedTorrentHandle)> =
        session.with_torrents(|iter| iter.map(|(id, handle)| (id, handle.clone())).next());
    let (id, handle, mode, fresh_add_ms) = match restored {
        Some((id, handle)) => (id, handle, "restored", Value::Null),
        None => {
            let add_started = Instant::now();
            let response = session
                .add_torrent(
                    AddTorrent::from_bytes(Bytes::from(torrent_bytes)),
                    Some(AddTorrentOptions {
                        output_folder: Some(path_str(data_dir)?),
                        overwrite: true,
                        disable_trackers: true,
                        ..Default::default()
                    }),
                )
                .await
                .context("child-check fresh add failed")?;
            let (id, handle) = expect_added(response)?;
            (id, handle, "added", json!(elapsed_ms(add_started)))
        }
    };

    wait_until_initialized(&handle, Duration::from_secs(180), "child-check").await?;
    let to_initialized_ms = elapsed_ms(started);
    let after_init = process_sample()?;
    wait_for_live(&handle, Duration::from_secs(30), "child-check").await?;
    let to_live_ms = elapsed_ms(started);
    let after_live = process_sample()?;
    let stats = handle.stats();

    emit_event(&json!({
        "event": "ready",
        "pid": std::process::id(),
        "mode": mode,
        "fastresume": fastresume,
        "id": id,
        "session_new_ms": session_new_ms,
        "fresh_add_ms": fresh_add_ms,
        "to_initialized_ms": to_initialized_ms,
        "to_live_ms": to_live_ms,
        "io": {
            "before": before,
            "after_session": after_session,
            "after_init": after_init,
            "after_live": after_live,
            "session_creation_read_bytes": after_session.io_read_bytes.saturating_sub(before.io_read_bytes),
            "session_creation_write_bytes": after_session.io_write_bytes.saturating_sub(before.io_write_bytes),
            "init_read_bytes": after_init.io_read_bytes.saturating_sub(after_session.io_read_bytes),
            "init_write_bytes": after_init.io_write_bytes.saturating_sub(after_session.io_write_bytes),
            "ready_read_bytes": after_live.io_read_bytes.saturating_sub(before.io_read_bytes),
            "ready_write_bytes": after_live.io_write_bytes.saturating_sub(before.io_write_bytes),
            "ready_read_ops": after_live.io_read_ops.saturating_sub(before.io_read_ops),
            "ready_write_ops": after_live.io_write_ops.saturating_sub(before.io_write_ops),
        },
        "stats": stats_summary(&stats),
    }))?;

    tokio::time::sleep(Duration::from_millis(hold_ms)).await;
    session.stop().await;
    Ok(())
}

pub async fn child_seeder(torrent_path: &Path, data_dir: &Path, hold_ms: u64) -> Result<()> {
    let torrent_bytes = std::fs::read(torrent_path)
        .with_context(|| format!("failed to read {}", torrent_path.display()))?;
    let mut options = local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    );
    options.disable_trackers = true;
    let session = Session::new_with_opts(data_dir.to_path_buf(), options)
        .await
        .context("persist seeder session creation failed")?;
    let listen_addr = session
        .listen_addr()
        .context("persist seeder has no listen address")?;
    let response = session
        .add_torrent(
            AddTorrent::from_bytes(Bytes::from(torrent_bytes)),
            Some(AddTorrentOptions {
                output_folder: Some(path_str(data_dir)?),
                overwrite: true,
                disable_trackers: true,
                ..Default::default()
            }),
        )
        .await
        .context("persist seeder add failed")?;
    let (id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(180), "persist seeder").await?;
    wait_for_live(&handle, Duration::from_secs(30), "persist seeder").await?;
    let stats = handle.stats();
    ensure!(
        stats.progress_bytes == stats.total_bytes,
        "persist seeder incomplete: {}/{}",
        stats.progress_bytes,
        stats.total_bytes
    );
    emit_event(&json!({
        "event": "ready",
        "pid": std::process::id(),
        "id": id,
        "listen_addr": listen_addr.to_string(),
        "progress_bytes": stats.progress_bytes,
        "total_bytes": stats.total_bytes,
    }))?;
    tokio::time::sleep(Duration::from_millis(hold_ms)).await;
    session.stop().await;
    Ok(())
}

pub async fn child_leecher(
    torrent_path: &Path,
    data_dir: &Path,
    persist_dir: &Path,
    limit_bps: u32,
    hold_ms: u64,
) -> Result<()> {
    let torrent_bytes = std::fs::read(torrent_path)
        .with_context(|| format!("failed to read {}", torrent_path.display()))?;
    let mut options = child_session_options(persist_dir, true);
    options.ratelimits = LimitsConfig {
        download_bps: Some(nz(limit_bps)?),
        upload_bps: None,
    };
    let session = Session::new_with_opts(data_dir.to_path_buf(), options)
        .await
        .context("persist leecher session creation failed")?;
    let listen_addr = session
        .listen_addr()
        .context("persist leecher has no listen address")?;
    let started = Instant::now();
    let response = session
        .add_torrent(
            AddTorrent::from_bytes(Bytes::from(torrent_bytes)),
            Some(AddTorrentOptions {
                output_folder: Some(path_str(data_dir)?),
                overwrite: true,
                force_tracker_interval: Some(Duration::from_secs(1)),
                ..Default::default()
            }),
        )
        .await
        .context("persist leecher add failed")?;
    let (id, handle) = expect_added(response)?;
    emit_event(&json!({
        "event": "added",
        "pid": std::process::id(),
        "id": id,
        "listen_addr": listen_addr.to_string(),
        "add_return_ms": elapsed_ms(started),
    }))?;
    wait_until_initialized(&handle, Duration::from_secs(60), "persist leecher").await?;
    wait_for_live(&handle, Duration::from_secs(30), "persist leecher").await?;
    emit_event(&json!({
        "event": "live",
        "ms": elapsed_ms(started),
        "stats": stats_summary(&handle.stats()),
    }))?;
    loop {
        let stats = handle.stats();
        let sample = process_sample()?;
        emit_event(&json!({
            "event": "progress",
            "ms": elapsed_ms(started),
            "state": state_name(&stats.state),
            "progress_bytes": stats.progress_bytes,
            "total_bytes": stats.total_bytes,
            "finished": stats.finished,
            "uploaded_bytes": stats.uploaded_bytes,
            "io_read_bytes": sample.io_read_bytes,
            "io_write_bytes": sample.io_write_bytes,
        }))?;
        if stats.finished || elapsed_ms(started) >= hold_ms {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(hold_ms)).await;
    session.stop().await;
    Ok(())
}

pub async fn child_resume(data_dir: &Path, persist_dir: &Path, hold_ms: u64) -> Result<()> {
    let before = process_sample()?;
    let started = Instant::now();
    let session = Session::new_with_opts(
        data_dir.to_path_buf(),
        child_session_options(persist_dir, true),
    )
    .await
    .context("persist resume session creation failed")?;
    let session_new_ms = elapsed_ms(started);
    let after_session = process_sample()?;
    let mut restored: Vec<(usize, ManagedTorrentHandle)> =
        session.with_torrents(|iter| iter.map(|(id, handle)| (id, handle.clone())).collect());
    ensure!(
        restored.len() == 1,
        "persist resume expected 1 restored torrent, found {}",
        restored.len()
    );
    let (id, handle) = restored.pop().context("missing restored torrent")?;
    let stats_before_init = handle.stats();
    wait_until_initialized(&handle, Duration::from_secs(120), "persist resume").await?;
    let to_initialized_ms = elapsed_ms(started);
    let after_init = process_sample()?;
    let stats_after_init = handle.stats();
    emit_event(&json!({
        "event": "resumed",
        "pid": std::process::id(),
        "id": id,
        "session_new_ms": session_new_ms,
        "to_initialized_ms": to_initialized_ms,
        "io": {
            "before": before,
            "after_session": after_session,
            "after_init": after_init,
            "session_creation_read_bytes": after_session.io_read_bytes.saturating_sub(before.io_read_bytes),
            "session_creation_write_bytes": after_session.io_write_bytes.saturating_sub(before.io_write_bytes),
            "init_read_bytes": after_init.io_read_bytes.saturating_sub(after_session.io_read_bytes),
            "init_write_bytes": after_init.io_write_bytes.saturating_sub(after_session.io_write_bytes),
            "startup_read_bytes": after_init.io_read_bytes.saturating_sub(before.io_read_bytes),
            "startup_write_bytes": after_init.io_write_bytes.saturating_sub(before.io_write_bytes),
            "startup_read_ops": after_init.io_read_ops.saturating_sub(before.io_read_ops),
        },
        "stats_before_init": stats_summary(&stats_before_init),
        "stats_after_init": stats_summary(&stats_after_init),
    }))?;

    let complete_started = Instant::now();
    wait_until_completed(&handle, Duration::from_secs(300), "persist resume").await?;
    let complete_ms = elapsed_ms(complete_started);
    let after_complete = process_sample()?;
    let stats = handle.stats();
    let file_path = data_dir.join("payload.bin");
    let sha256 = sha256_file(&file_path).await?;
    emit_event(&json!({
        "event": "completed",
        "total_ms": elapsed_ms(started),
        "complete_ms": complete_ms,
        "sha256": sha256,
        "stats": stats_summary(&stats),
        "io_read_bytes_total": after_complete.io_read_bytes.saturating_sub(before.io_read_bytes),
        "io_write_bytes_total": after_complete.io_write_bytes.saturating_sub(before.io_write_bytes),
    }))?;
    tokio::time::sleep(Duration::from_millis(hold_ms)).await;
    session.stop().await;
    Ok(())
}

// ---------------------------------------------------------------------------
// Parent orchestration
// ---------------------------------------------------------------------------

struct ChildHandle {
    child: Child,
    stdout: Lines<BufReader<ChildStdout>>,
}

async fn spawn_self(args: &[String]) -> Result<ChildHandle> {
    let exe = std::env::current_exe().context("cannot resolve harness executable")?;
    let mut command = tokio::process::Command::new(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .with_context(|| format!("failed to spawn child {args:?}"))?;
    let stdout = child.stdout.take().context("child stdout was not piped")?;
    Ok(ChildHandle {
        child,
        stdout: BufReader::new(stdout).lines(),
    })
}

impl ChildHandle {
    async fn next_event(&mut self, timeout: Duration, label: &str) -> Result<Value> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let line = tokio::time::timeout_at(deadline, self.stdout.next_line())
                .await
                .map_err(|_| anyhow!("{label}: timed out waiting for child event"))??;
            let Some(line) = line else {
                bail!("{label}: child closed stdout before emitting the expected event");
            };
            if let Some(rest) = line.strip_prefix("EVENT ") {
                let value: Value = serde_json::from_str(rest)
                    .with_context(|| format!("{label}: invalid child event JSON"))?;
                return Ok(value);
            }
            tracing::debug!(%line, "{label}: child stdout");
        }
    }

    async fn kill_forced(&mut self, label: &str) -> Result<Value> {
        if let Err(error) = self.child.start_kill() {
            tracing::warn!(%error, "{label}: start_kill reported an error; waiting anyway");
        }
        let status = tokio::time::timeout(Duration::from_secs(15), self.child.wait())
            .await
            .map_err(|_| anyhow!("{label}: timed out waiting for killed child"))??;
        Ok(json!({
            "forced_kill": true,
            "success": status.success(),
            "code": status.code(),
        }))
    }

    async fn wait_exit(&mut self, timeout: Duration, label: &str) -> Result<Value> {
        let status = tokio::time::timeout(timeout, self.child.wait())
            .await
            .map_err(|_| anyhow!("{label}: timed out waiting for child exit"))??;
        Ok(json!({
            "success": status.success(),
            "code": status.code(),
        }))
    }
}

fn arg_strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

async fn run_check_child(
    torrent_path: &Path,
    data_dir: &Path,
    persist_dir: &Path,
    fastresume: bool,
    hold_ms: u64,
    hold_before_kill: Duration,
    label: &str,
) -> Result<Value> {
    let args = arg_strings(&[
        "persist-child-check",
        &path_str(torrent_path)?,
        &path_str(data_dir)?,
        &path_str(persist_dir)?,
        if fastresume { "true" } else { "false" },
        &hold_ms.to_string(),
    ]);
    let mut child = spawn_self(&args).await?;
    let ready = child.next_event(Duration::from_secs(240), label).await?;
    let ready_ms = ready.get("to_live_ms").and_then(Value::as_u64).unwrap_or(0);
    // Hold the child alive so the kill lands after startup has fully settled.
    tokio::time::sleep(hold_before_kill).await;
    let kill = child.kill_forced(label).await?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    Ok(json!({
        "label": label,
        "fastresume": fastresume,
        "ready": ready,
        "ready_ms": ready_ms,
        "hold_before_kill_ms": u64::try_from(hold_before_kill.as_millis()).unwrap_or(u64::MAX),
        "kill": kill,
    }))
}

pub async fn run_persist(workdir: &Path) -> Result<Value> {
    let wd = workdir.join("persist");
    reset_dir(&wd)?;
    let server = TestServer::start().await?;
    let spawner = BlockingSpawner::new(2);

    // ---------------- Part A ----------------
    let a_seed_dir = wd.join("a").join("seed");
    let a_data_dir = wd.join("a").join("data");
    let a_persist_dir = wd.join("a").join("persist");
    reset_dir(&a_seed_dir)?;
    reset_dir(&a_data_dir)?;
    reset_dir(&a_persist_dir)?;
    let a_seed_file = a_seed_dir.join("payload.bin");

    let seed_gen_started = Instant::now();
    write_pattern_file(&a_seed_file, PART_A_SIZE, 301)?;
    std::fs::copy(&a_seed_file, a_data_dir.join("payload.bin"))
        .context("failed to copy part A seed into data dir")?;
    let a_torrent_res = create_torrent(
        &a_seed_file,
        CreateTorrentOptions {
            name: None,
            trackers: vec![server.tracker_url("persist-a")],
            piece_length: Some(PIECE_LEN),
        },
        &spawner,
    )
    .await
    .context("failed to create part A torrent")?;
    let a_torrent = a_torrent_res.as_bytes()?;
    let a_torrent_path = wd.join("a").join("payload.torrent");
    std::fs::write(&a_torrent_path, a_torrent.as_ref())?;
    let a_seed_sha = sha256_file(&a_seed_file).await?;
    let a_generate_ms = elapsed_ms(seed_gen_started);

    let a_hold_ms = 30_000u64;
    let hold_before_kill = Duration::from_millis(1500);
    let a_run1 = run_check_child(
        &a_torrent_path,
        &a_data_dir,
        &a_persist_dir,
        true,
        a_hold_ms,
        hold_before_kill,
        "part-a-run1-fresh",
    )
    .await?;
    let a_persisted_after_run1 = persistence_summary(&a_persist_dir)?;
    let a_run2 = run_check_child(
        &a_torrent_path,
        &a_data_dir,
        &a_persist_dir,
        true,
        a_hold_ms,
        hold_before_kill,
        "part-a-run2-fastresume",
    )
    .await?;
    let a_persisted_after_run2 = persistence_summary(&a_persist_dir)?;
    let a_run3 = run_check_child(
        &a_torrent_path,
        &a_data_dir,
        &a_persist_dir,
        false,
        a_hold_ms,
        hold_before_kill,
        "part-a-run3-no-fastresume",
    )
    .await?;
    let a_persisted_after_run3 = persistence_summary(&a_persist_dir)?;

    let a_seed_after = sha256_file(&a_data_dir.join("payload.bin")).await?;
    ensure!(
        a_seed_after == a_seed_sha,
        "part A data file changed after child runs"
    );

    let part_a = json!({
        "seed_generate_and_copy_ms": a_generate_ms,
        "size_bytes": PART_A_SIZE,
        "size_mib": PART_A_SIZE / MIB,
        "piece_length_bytes": PIECE_LEN,
        "total_pieces": PART_A_SIZE / PIECE_LEN_U64,
        "seed_sha256": a_seed_sha,
        "data_sha256_after_runs": a_seed_after,
        "first_run": a_run1,
        "fastresume_restart": a_run2,
        "no_fastresume_restart": a_run3,
        "persisted_after_run1": a_persisted_after_run1,
        "persisted_after_run2": a_persisted_after_run2,
        "persisted_after_run3": a_persisted_after_run3,
    });

    // ---------------- Part B ----------------
    let b_seed_dir = wd.join("b").join("seed");
    let b_data_dir = wd.join("b").join("data");
    let b_persist_dir = wd.join("b").join("persist");
    reset_dir(&b_seed_dir)?;
    reset_dir(&b_data_dir)?;
    reset_dir(&b_persist_dir)?;
    let b_seed_file = b_seed_dir.join("payload.bin");
    let b_gen_started = Instant::now();
    write_pattern_file(&b_seed_file, PART_B_SIZE, 302)?;
    let b_torrent_res = create_torrent(
        &b_seed_file,
        CreateTorrentOptions {
            name: None,
            trackers: vec![server.tracker_url("persist")],
            piece_length: Some(PIECE_LEN),
        },
        &spawner,
    )
    .await
    .context("failed to create part B torrent")?;
    let b_torrent = b_torrent_res.as_bytes()?;
    let b_torrent_path = wd.join("b").join("payload.torrent");
    std::fs::write(&b_torrent_path, b_torrent.as_ref())?;
    let b_seed_sha = sha256_file(&b_seed_file).await?;
    let b_generate_ms = elapsed_ms(b_gen_started);

    let seeder_args = arg_strings(&[
        "persist-child-seeder",
        &path_str(&b_torrent_path)?,
        &path_str(&b_seed_dir)?,
        "600000",
    ]);
    let mut seeder = spawn_self(&seeder_args).await?;
    let seeder_ready = seeder
        .next_event(Duration::from_secs(180), "part-b-seeder")
        .await?;
    let seeder_addr_str = seeder_ready
        .get("listen_addr")
        .and_then(Value::as_str)
        .context("part B seeder did not report listen_addr")?;
    let seeder_addr: SocketAddr = seeder_addr_str
        .parse()
        .with_context(|| format!("invalid seeder listen address {seeder_addr_str}"))?;
    server.set_peers("/announce/persist", vec![seeder_addr])?;

    // Leecher: download at limit, then kill once threshold reached.
    let leecher_args = arg_strings(&[
        "persist-child-leecher",
        &path_str(&b_torrent_path)?,
        &path_str(&b_data_dir)?,
        &path_str(&b_persist_dir)?,
        &PART_B_LIMIT_BPS.to_string(),
        "600000",
    ]);
    let mut leecher = spawn_self(&leecher_args).await?;
    let leecher_added = leecher
        .next_event(Duration::from_secs(60), "part-b-leecher-added")
        .await?;
    let leecher_live = leecher
        .next_event(Duration::from_secs(60), "part-b-leecher-live")
        .await?;
    let mut progress_events = 0u64;
    let mut first_progress_ms: Option<u64> = None;
    let mut first_positive_progress_ms: Option<u64> = None;
    let mut last_progress: Value = Value::Null;
    let kill_deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let killed_progress_bytes = loop {
        if tokio::time::Instant::now() >= kill_deadline {
            let _ = leecher.kill_forced("part-b-leecher-timeout").await;
            bail!(
                "part B leecher did not reach {PART_B_KILL_THRESHOLD} bytes before deadline (last: {last_progress})"
            );
        }
        let event = leecher
            .next_event(Duration::from_secs(30), "part-b-leecher-progress")
            .await?;
        let kind = event.get("event").and_then(Value::as_str).unwrap_or("");
        if kind != "progress" {
            continue;
        }
        progress_events = progress_events.saturating_add(1);
        let progress = event
            .get("progress_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let ms = event.get("ms").and_then(Value::as_u64).unwrap_or(0);
        if first_progress_ms.is_none() {
            first_progress_ms = Some(ms);
        }
        if progress > 0 && first_positive_progress_ms.is_none() {
            first_positive_progress_ms = Some(ms);
        }
        last_progress = event;
        if progress >= PART_B_KILL_THRESHOLD {
            break progress;
        }
    };
    let leecher_killed_at_ms = last_progress.get("ms").and_then(Value::as_u64).unwrap_or(0);
    let leecher_kill = leecher.kill_forced("part-b-leecher").await?;
    let leecher_io_at_kill = json!({
        "read_bytes": last_progress.get("io_read_bytes").cloned().unwrap_or(Value::Null),
        "write_bytes": last_progress.get("io_write_bytes").cloned().unwrap_or(Value::Null),
    });
    tokio::time::sleep(Duration::from_millis(800)).await;

    let b_persisted_before_resume = persistence_summary(&b_persist_dir)?;
    let persisted_bits = b_persisted_before_resume
        .get("bitv_set_bits")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let persisted_bytes_from_bits = persisted_bits.saturating_mul(PIECE_LEN_U64);
    let partial_file_len = std::fs::metadata(b_data_dir.join("payload.bin"))
        .map(|m| m.len())
        .unwrap_or(0);

    // Resume child.
    let resume_args = arg_strings(&[
        "persist-child-resume",
        &path_str(&b_data_dir)?,
        &path_str(&b_persist_dir)?,
        "300",
    ]);
    let mut resume = spawn_self(&resume_args).await?;
    let resumed = resume
        .next_event(Duration::from_secs(120), "part-b-resume")
        .await?;
    ensure!(
        resumed.get("event").and_then(Value::as_str) == Some("resumed"),
        "part B resume child reported unexpected event: {resumed}"
    );
    let completed = resume
        .next_event(Duration::from_secs(300), "part-b-resume-completed")
        .await?;
    ensure!(
        completed.get("event").and_then(Value::as_str) == Some("completed"),
        "part B resume child reported unexpected completion event: {completed}"
    );
    let resume_exit = resume
        .wait_exit(Duration::from_secs(30), "part-b-resume")
        .await?;
    ensure!(
        resume_exit
            .get("success")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        "part B resume child exited unsuccessfully: {resume_exit}"
    );

    let seeder_kill = seeder.kill_forced("part-b-seeder").await?;
    let b_persisted_after_resume = persistence_summary(&b_persist_dir)?;
    let b_final_file = b_data_dir.join("payload.bin");
    let b_final_sha = sha256_file(&b_final_file).await?;
    let resume_progress_after_init = resumed
        .get("stats_after_init")
        .and_then(|s| s.get("progress_bytes"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let completed_sha = completed
        .get("sha256")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let tracks = resumed
        .get("io")
        .and_then(|io| io.get("startup_read_bytes"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let part_b = json!({
        "seed_generate_ms": b_generate_ms,
        "size_bytes": PART_B_SIZE,
        "size_mib": PART_B_SIZE / MIB,
        "piece_length_bytes": PIECE_LEN,
        "total_pieces": PART_B_SIZE / PIECE_LEN_U64,
        "seed_sha256": b_seed_sha,
        "seeder": {
            "ready": seeder_ready,
            "kill": seeder_kill,
        },
        "leecher": {
            "limit_bps": PART_B_LIMIT_BPS,
            "added": leecher_added,
            "live": leecher_live,
            "progress_events": progress_events,
            "first_progress_ms": first_progress_ms,
            "first_positive_progress_ms": first_positive_progress_ms,
            "last_event": last_progress,
            "killed_at_ms": leecher_killed_at_ms,
            "killed_progress_bytes": killed_progress_bytes,
            "kill": leecher_kill,
            "parent_io_after_kill": sample_json().ok(),
        },
        "persisted_before_resume": b_persisted_before_resume,
        "persisted_bitv_bytes": persisted_bytes_from_bits,
        "persisted_bitv_mib": persisted_bytes_from_bits / MIB,
        "partial_file_len_bytes": partial_file_len,
        "resumed": resumed,
        "resume_restored_bytes_match_bitv": resume_progress_after_init == persisted_bytes_from_bits,
        "resume_startup_read_bytes": tracks,
        "resume_exit": resume_exit,
        "completed": completed,
        "final_sha256": b_final_sha,
        "completed_event_sha256": completed_sha,
        "final_sha_matches_seed": b_final_sha == b_seed_sha,
        "completed_event_sha_matches_seed": completed_sha == b_seed_sha,
        "persisted_after_resume": b_persisted_after_resume,
        "leecher_io_at_kill": leecher_io_at_kill,
    });

    server.stop();
    Ok(json!({
        "librqbit_version": librqbit::version(),
        "part_a": part_a,
        "part_b": part_b,
    }))
}
