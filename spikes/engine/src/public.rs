//! Public network scenario: legal Debian ISO via magnet, verify SHA256, seed to a
//! second local session.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use bytes::Bytes;
use librqbit::{
    AddTorrent, AddTorrentOptions, DhtSessionConfig, ListenerMode, ListenerOptions, Magnet,
    Session, SessionOptions, SessionPersistenceConfig,
};
use serde_json::{Value, json};

use crate::util::{
    MIB, ManagedTorrentHandle, add_opts, elapsed_ms, expect_added, expect_list_only, path_str,
    persistence_summary, reset_dir, sha256_file, state_name, stats_summary, stop_session,
    wait_until_completed, wait_until_initialized,
};

const TORRENT_URL: &str = "https://cdimage.debian.org/debian-cd/current/amd64/bt-cd/debian-13.8.0-amd64-netinst.iso.torrent";
const SHA256SUMS_URL: &str = "https://cdimage.debian.org/debian-cd/current/amd64/iso-cd/SHA256SUMS";

async fn fetch_url(client: &reqwest::Client, url: &str) -> Result<(Bytes, Value)> {
    let started = Instant::now();
    let response = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("request to {url} failed"))?;
    let status = response.status();
    let final_url = response.url().to_string();
    let bytes = response
        .bytes()
        .await
        .with_context(|| format!("failed reading body from {url}"))?;
    let ms = elapsed_ms(started);
    if !status.is_success() {
        bail!("HTTP status {status} from {url}");
    }
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    Ok((
        bytes,
        json!({
            "url": url,
            "final_url": final_url,
            "status": status.as_u16(),
            "ms": ms,
            "bytes": len,
        }),
    ))
}

fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let Some(name) = parts.next() else { continue };
        let name = name.trim_start_matches('*');
        let base = name.rsplit('/').next().unwrap_or(name);
        if base == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn network_session_options(
    persist_dir: Option<&Path>,
    listen_addr: SocketAddr,
    mode: ListenerMode,
) -> SessionOptions {
    SessionOptions {
        dht: Some(DhtSessionConfig {
            bootstrap_addrs: None,
            port: None,
            persistence: None,
        }),
        disable_local_service_discovery: true,
        fastresume: persist_dir.is_some(),
        persistence: persist_dir.map(|dir| SessionPersistenceConfig::Json {
            folder: Some(dir.to_path_buf()),
        }),
        listen: Some(ListenerOptions {
            mode,
            listen_addr,
            enable_upnp_port_forwarding: false,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn local_alias(addr: SocketAddr) -> SocketAddr {
    match addr.ip() {
        IpAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), addr.port()),
        IpAddr::V6(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), addr.port()),
    }
}

fn with_failure(
    mut report: serde_json::Map<String, Value>,
    stage: &str,
    error: &anyhow::Error,
) -> Value {
    report.insert("ok".to_owned(), json!(false));
    report.insert("failed_stage".to_owned(), json!(stage));
    report.insert("error".to_owned(), json!(format!("{error:#}")));
    Value::Object(report)
}

struct LocalSeed<'a> {
    seeder: &'a Arc<Session>,
    seeder_handle: &'a ManagedTorrentHandle,
    seeder_id: usize,
    seeder_listen: SocketAddr,
    seeder_local: SocketAddr,
    torrent_bytes: &'a Bytes,
    torrent_name: &'a str,
    expected_sha: &'a str,
    leecher_dir: &'a Path,
    timeout: Duration,
    max_attempts: u32,
}

/// Serve the completed file from `seeder` to a second, local, tracker-less
/// leecher session that connects to `seeder_local` as its only initial peer.
/// Each attempt uses a fresh leecher session, so a failed initial-peer connect
/// (possible while the seeder is flooded by the public swarm) is retried.
async fn seed_to_local(input: LocalSeed<'_>) -> Result<Value> {
    let attempts = input.max_attempts.max(1);
    let mut failures: Vec<String> = Vec::new();
    for attempt in 1..=attempts {
        match seed_to_local_once(&input).await {
            Ok(mut value) => {
                if let Some(object) = value.as_object_mut() {
                    object.insert("attempt".to_owned(), json!(attempt));
                    object.insert("failed_attempts".to_owned(), json!(failures));
                }
                return Ok(value);
            }
            Err(error) => failures.push(format!("attempt {attempt}: {error:#}")),
        }
    }
    bail!(
        "local seeding failed after {attempts} attempt(s): {}",
        failures.join(" | ")
    )
}

async fn seed_to_local_once(input: &LocalSeed<'_>) -> Result<Value> {
    let leecher_dir = input.leecher_dir;
    reset_dir(leecher_dir)?;
    let mut leecher_options = crate::util::local_session_options(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        ListenerMode::TcpOnly,
    );
    leecher_options.disable_trackers = true;
    let leecher = Session::new_with_opts(leecher_dir.to_path_buf(), leecher_options)
        .await
        .context("local seed leecher session creation failed")?;
    let leecher_listen = leecher.listen_addr();
    let seeder_upload_before = input.seeder_handle.stats().uploaded_bytes;
    let mut options = add_opts(leecher_dir)?;
    options.disable_trackers = true;
    options.initial_peers = Some(vec![input.seeder_local]);
    let seed_started = Instant::now();
    let run: Result<Value> = async {
        let response = leecher
            .add_torrent(
                AddTorrent::from_bytes(input.torrent_bytes.clone()),
                Some(options),
            )
            .await
            .context("local seed leecher add failed")?;
        let (leecher_id, leecher_handle) = expect_added(response)?;
        wait_until_initialized(&leecher_handle, Duration::from_secs(60), "seed leecher").await?;
        if let Err(error) =
            wait_until_completed(&leecher_handle, input.timeout, "seed leecher").await
        {
            let leecher_api = librqbit::Api::new(leecher.clone(), None);
            let seeder_api = librqbit::Api::new(input.seeder.clone(), None);
            let diagnostics = json!({
                "leecher_stats": stats_summary(&leecher_handle.stats()),
                "leecher_peers_all": crate::util::peer_stats_all_value(&leecher_api, leecher_id)
                    .unwrap_or(Value::Null),
                "seeder_stats": stats_summary(&input.seeder_handle.stats()),
                "seeder_peers": crate::util::peer_snapshot_value(&seeder_api, input.seeder_id)
                    .unwrap_or(Value::Null),
                "seeder_session_stats": seeder_api.api_session_stats(),
            });
            bail!("{error:#}; diagnostics={diagnostics}");
        }
        let seed_ms = elapsed_ms(seed_started);
        let leecher_sha = sha256_file(&leecher_dir.join(input.torrent_name)).await?;
        let seeder_upload_after = input.seeder_handle.stats().uploaded_bytes;
        let api = librqbit::Api::new(leecher.clone(), None);
        let leecher_peers = crate::util::peer_snapshot_value(&api, leecher_id)?;
        let seeder_api = librqbit::Api::new(input.seeder.clone(), None);
        let seeder_peers = crate::util::peer_snapshot_value(&seeder_api, input.seeder_id)?;
        Ok(json!({
            "seeder_listen_addr": input.seeder_listen.to_string(),
            "seeder_local_addr": input.seeder_local.to_string(),
            "leecher_listen_addr": leecher_listen.map(|a| a.to_string()),
            "seed_ms": seed_ms,
            "leecher_sha256": leecher_sha,
            "leecher_sha256_matches": leecher_sha == input.expected_sha,
            "seeder_uploaded_bytes_before": seeder_upload_before,
            "seeder_uploaded_bytes_after": seeder_upload_after,
            "seeder_uploaded_delta_bytes": seeder_upload_after.saturating_sub(seeder_upload_before),
            "leecher_stats": stats_summary(&leecher_handle.stats()),
            "leecher_peer_stats": leecher_peers,
            "leecher_peer_count": crate::util::peer_count(&leecher_peers),
            "leecher_conn_kinds": crate::util::peer_conn_kinds(&leecher_peers),
            "seeder_peer_stats": seeder_peers,
            "seeder_peer_count": crate::util::peer_count(&seeder_peers),
            "seeder_conn_kinds": crate::util::peer_conn_kinds(&seeder_peers),
        }))
    }
    .await;
    stop_session(&leecher).await;
    run
}

pub async fn run_public(workdir: &Path) -> Result<Value> {
    let wd = workdir.join("public");
    reset_dir(&wd)?;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(120))
        .user_agent("swarm-engine-spike/0.1 (T0.2 evaluation)")
        .build()
        .context("failed to build HTTP client")?;

    let mut report = serde_json::Map::new();
    report.insert("librqbit_version".to_owned(), json!(librqbit::version()));
    report.insert("torrent_url".to_owned(), json!(TORRENT_URL));
    report.insert("sha256sums_url".to_owned(), json!(SHA256SUMS_URL));

    // 1. Fetch the .torrent file.
    let (torrent_bytes, torrent_fetch) = match fetch_url(&client, TORRENT_URL).await {
        Ok(result) => result,
        Err(error) => return Ok(with_failure(report, "fetch_torrent", &error)),
    };
    report.insert("torrent_fetch".to_owned(), torrent_fetch);

    // 2. Parse the torrent for info-hash / name / trackers.
    let meta = match librqbit::torrent_from_bytes(&torrent_bytes) {
        Ok(meta) => meta,
        Err(error) => {
            let error = anyhow!("torrent parse failed: {error}");
            return Ok(with_failure(report, "parse_torrent", &error));
        }
    };
    let info_hash = meta.info_hash;
    let trackers: Vec<String> = meta
        .iter_announce()
        .filter_map(|raw| {
            std::str::from_utf8(raw.as_ref())
                .ok()
                .map(ToOwned::to_owned)
        })
        .collect();
    let torrent_name = meta
        .info
        .data
        .name
        .as_ref()
        .map(|name| String::from_utf8_lossy(name.as_ref()).into_owned())
        .context("torrent has no name")?;
    let torrent_length = meta.info.data.length.unwrap_or(0);
    let piece_length = meta.info.data.piece_length;
    let magnet = Magnet::from_id20(info_hash, trackers.clone(), None).to_string();
    report.insert(
        "torrent".to_owned(),
        json!({
            "info_hash": info_hash.as_string(),
            "name": torrent_name,
            "length_bytes": torrent_length,
            "length_mib": torrent_length / MIB,
            "piece_length_bytes": piece_length,
            "trackers": trackers,
            "magnet": magnet,
        }),
    );

    // 3. Fetch SHA256SUMS (best effort, recorded honestly).
    match fetch_url(&client, SHA256SUMS_URL).await {
        Ok((sums_bytes, sums_fetch)) => {
            let text = String::from_utf8_lossy(&sums_bytes);
            let expected = parse_sha256sums(&text, &torrent_name);
            report.insert(
                "sha256sums".to_owned(),
                json!({
                    "fetch": sums_fetch,
                    "expected_sha256": expected,
                    "matched_entry": expected.is_some(),
                }),
            );
        }
        Err(error) => {
            report.insert(
                "sha256sums".to_owned(),
                json!({
                    "fetch_error": format!("{error:#}"),
                    "expected_sha256": Value::Null,
                    "matched_entry": false,
                }),
            );
        }
    }
    let expected_sha = report
        .get("sha256sums")
        .and_then(|v| v.get("expected_sha256"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    // 4. Magnet list-only preview (metadata fetch).
    let preview_dir = wd.join("preview");
    std::fs::create_dir_all(&preview_dir)?;
    let preview_session = Session::new_with_opts(
        preview_dir.clone(),
        network_session_options(
            None,
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            ListenerMode::TcpAndUtp,
        ),
    )
    .await
    .context("preview session creation failed")?;
    let preview_started = Instant::now();
    let preview_result = tokio::time::timeout(
        Duration::from_secs(120),
        preview_session.add_torrent(
            AddTorrent::from_url(magnet.clone()),
            Some(AddTorrentOptions {
                list_only: true,
                ..Default::default()
            }),
        ),
    )
    .await;
    let preview = match preview_result {
        Err(_) => {
            stop_session(&preview_session).await;
            let error = anyhow!("magnet metadata preview timed out after 120s");
            return Ok(with_failure(report, "metadata_preview", &error));
        }
        Ok(Err(error)) => {
            stop_session(&preview_session).await;
            let error = anyhow!("magnet metadata preview failed: {error:#}");
            return Ok(with_failure(report, "metadata_preview", &error));
        }
        Ok(Ok(response)) => match expect_list_only(response) {
            Ok(preview) => preview,
            Err(error) => {
                stop_session(&preview_session).await;
                return Ok(with_failure(report, "metadata_preview", &error));
            }
        },
    };
    let preview_ms = elapsed_ms(preview_started);
    let preview_files: Vec<Value> = preview
        .info
        .iter_file_details()
        .enumerate()
        .map(|(index, details)| {
            json!({
                "index": index,
                "name": details.filename.to_string(),
                "len": details.len,
            })
        })
        .collect();
    let preview_seen_peers: Vec<String> =
        preview.seen_peers.iter().map(ToString::to_string).collect();
    let preview_torrent_bytes = preview.torrent_bytes.clone();
    report.insert(
        "metadata_preview".to_owned(),
        json!({
            "ms": preview_ms,
            "info_hash": preview.info_hash.as_string(),
            "info_hash_matches": preview.info_hash == info_hash,
            "files": preview_files,
            "output_folder": preview.output_folder.to_string_lossy(),
            "seen_peers_count": preview_seen_peers.len(),
            "seen_peers": preview_seen_peers,
            "torrent_bytes_len": preview.torrent_bytes.len(),
        }),
    );
    stop_session(&preview_session).await;

    // 5. Full magnet download with persistence + fastresume enabled.
    let data_dir = wd.join("data");
    let persist_dir = wd.join("persist");
    std::fs::create_dir_all(&data_dir)?;
    std::fs::create_dir_all(&persist_dir)?;
    let mut download_options = network_session_options(
        Some(&persist_dir),
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        ListenerMode::TcpAndUtp,
    );
    // Lift the default 256 pending incoming handshake checks: the public swarm
    // keeps that many slow or duplicate TCP connects open and can starve the
    // accept loop, including the local leecher we connect right after download.
    if let Some(listen) = download_options.listen.as_mut() {
        listen.max_pending_incoming_handshake_checks = 4096;
    }
    let session = Session::new_with_opts(data_dir.clone(), download_options)
        .await
        .context("download session creation failed")?;
    let listen_addr = session.listen_addr();
    let announce_port = session.announce_port();
    let add_started = Instant::now();
    let add_result = tokio::time::timeout(
        Duration::from_secs(240),
        session.add_torrent(
            AddTorrent::from_url(magnet.clone()),
            Some(AddTorrentOptions {
                output_folder: Some(path_str(&data_dir)?),
                overwrite: true,
                ..Default::default()
            }),
        ),
    )
    .await;
    let (id, handle) = match add_result {
        Err(_) => {
            stop_session(&session).await;
            let error = anyhow!("full magnet add timed out after 240s");
            return Ok(with_failure(report, "download", &error));
        }
        Ok(Err(error)) => {
            stop_session(&session).await;
            let error = anyhow!("full magnet add failed: {error:#}");
            return Ok(with_failure(report, "download", &error));
        }
        Ok(Ok(response)) => match expect_added(response) {
            Ok(pair) => pair,
            Err(error) => {
                stop_session(&session).await;
                return Ok(with_failure(report, "download", &error));
            }
        },
    };
    let add_return_ms = elapsed_ms(add_started);
    if let Err(error) = wait_until_initialized(&handle, Duration::from_secs(90), "public").await {
        stop_session(&session).await;
        return Ok(with_failure(report, "download", &error));
    }

    let samples: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let monitor_stop = Arc::new(AtomicBool::new(false));
    let monitor_handle = handle.clone();
    let monitor_samples = samples.clone();
    let monitor_stop_flag = monitor_stop.clone();
    let monitor_origin = Instant::now();
    let monitor = tokio::spawn(async move {
        loop {
            if monitor_stop_flag.load(Ordering::Relaxed) {
                break;
            }
            let stats = monitor_handle.stats();
            let sample = json!({
                "ms": elapsed_ms(monitor_origin),
                "state": state_name(&stats.state),
                "progress_bytes": stats.progress_bytes,
                "total_bytes": stats.total_bytes,
                "uploaded_bytes": stats.uploaded_bytes,
                "finished": stats.finished,
            });
            tracing::info!(
                progress_mib = stats.progress_bytes / MIB,
                total_mib = stats.total_bytes / MIB,
                state = state_name(&stats.state),
                "public download progress"
            );
            if let Ok(mut guard) = monitor_samples.lock() {
                guard.push(sample);
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });

    let download_started = Instant::now();
    let completion =
        wait_until_completed(&handle, Duration::from_secs(1200), "public download").await;
    let download_ms = elapsed_ms(download_started);
    monitor_stop.store(true, Ordering::Relaxed);
    monitor.abort();
    let _ = monitor.await;

    if let Err(error) = completion {
        let collected = samples
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        stop_session(&session).await;
        report.insert(
            "download".to_owned(),
            json!({
                "add_return_ms": add_return_ms,
                "session_listen_addr": listen_addr.map(|a| a.to_string()),
                "announce_port": announce_port,
                "progress_samples": collected,
                "stats": stats_summary(&handle.stats()),
            }),
        );
        return Ok(with_failure(report, "download", &error));
    }

    let download_stats = handle.stats();
    let completed_sample = crate::util::sample_json().unwrap_or(Value::Null);
    let iso_path = data_dir.join(&torrent_name);
    ensure!(
        iso_path.exists(),
        "downloaded ISO missing at {}",
        iso_path.display()
    );
    let iso_sha = sha256_file(&iso_path).await?;
    let sha_matches_expected = expected_sha
        .as_ref()
        .map(|expected| expected.eq_ignore_ascii_case(&iso_sha))
        .unwrap_or(false);
    let progress_samples = samples
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let persisted = persistence_summary(&persist_dir)?;
    let session_stats =
        serde_json::to_value(librqbit::Api::new(session.clone(), None).api_session_stats())?;
    report.insert(
        "download".to_owned(),
        json!({
            "add_return_ms": add_return_ms,
            "download_ms": download_ms,
            "session_listen_addr": listen_addr.map(|a| a.to_string()),
            "announce_port": announce_port,
            "file_path": iso_path.to_string_lossy(),
            "file_bytes": std::fs::metadata(&iso_path).map(|m| m.len()).unwrap_or(0),
            "sha256": iso_sha,
            "expected_sha256": expected_sha,
            "sha256_matches": sha_matches_expected,
            "avg_bytes_per_sec": download_stats
                .total_bytes
                .saturating_mul(1000)
                .checked_div(download_ms)
                .unwrap_or(0),
            "stats": stats_summary(&download_stats),
            "session_stats": session_stats,
            "progress_samples": progress_samples,
            "persisted": persisted,
            "process_sample_after_download": completed_sample,
        }),
    );

    if expected_sha.is_none() {
        stop_session(&session).await;
        let error = anyhow!("SHA256SUMS did not contain an entry for {torrent_name}");
        return Ok(with_failure(report, "verify", &error));
    }
    if !sha_matches_expected {
        stop_session(&session).await;
        let error = anyhow!("downloaded ISO SHA256 does not match SHA256SUMS");
        return Ok(with_failure(report, "verify", &error));
    }

    // 6. Seed the completed ISO to a second local leecher session.
    let seed_result: Result<Value> = async {
        let public_listen = listen_addr.context("seeder has no listen address")?;
        let seeder_local = local_alias(public_listen);
        let leecher_dir = wd.join("seed-leecher");
        seed_to_local(LocalSeed {
            seeder: &session,
            seeder_handle: &handle,
            seeder_id: id,
            seeder_listen: public_listen,
            seeder_local,
            torrent_bytes: &preview_torrent_bytes,
            torrent_name: &torrent_name,
            expected_sha: &iso_sha,
            leecher_dir: &leecher_dir,
            timeout: Duration::from_secs(120),
            max_attempts: 3,
        })
        .await
    }
    .await;
    stop_session(&session).await;

    match seed_result {
        Ok(seeding) => {
            let leecher_matches = seeding
                .get("leecher_sha256_matches")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            report.insert("seeding".to_owned(), seeding);
            report.insert("ok".to_owned(), json!(leecher_matches));
            report.insert("failed_stage".to_owned(), Value::Null);
            report.insert("error".to_owned(), Value::Null);
            Ok(Value::Object(report))
        }
        Err(error) => Ok(with_failure(report, "seed", &error)),
    }
}

fn find_persisted_torrent(persist_dir: &Path) -> Result<std::path::PathBuf> {
    let entries = std::fs::read_dir(persist_dir)
        .with_context(|| format!("failed to read {}", persist_dir.display()))?;
    for entry in entries {
        let entry = entry.context("failed to walk persistence directory")?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("torrent") {
            return Ok(path);
        }
    }
    bail!(
        "no persisted .torrent in {}; run the public scenario first",
        persist_dir.display()
    )
}

/// Restore the seeder from the persistence directory left by `public`, then seed
/// the already-downloaded ISO to a fresh local leecher session.
///
/// Optional `starve_connections` opens that many loopback TCP connections that
/// complete the TCP handshake, send no BitTorrent handshake, and reconnect after
/// 8 s. `timeout` bounds the leecher wait, so the listener starvation can be
/// observed as a recorded failure instead of a long hang.
pub async fn run_seed(
    workdir: &Path,
    starve_connections: usize,
    timeout: Duration,
    max_pending: usize,
) -> Result<Value> {
    let wd = workdir.join("public");
    let data_dir = wd.join("data");
    let persist_dir = wd.join("persist");
    let leecher_dir = wd.join("seed-leecher");

    let torrent_path = find_persisted_torrent(&persist_dir)?;
    let torrent_bytes = Bytes::from(
        std::fs::read(&torrent_path)
            .with_context(|| format!("failed to read {}", torrent_path.display()))?,
    );
    let meta = librqbit::torrent_from_bytes(&torrent_bytes)
        .context("failed to parse persisted torrent")?;
    let torrent_name = meta
        .info
        .data
        .name
        .as_ref()
        .map(|name| String::from_utf8_lossy(name.as_ref()).into_owned())
        .context("persisted torrent has no name")?;
    let iso_path = data_dir.join(&torrent_name);
    ensure!(
        iso_path.exists(),
        "downloaded file missing at {}",
        iso_path.display()
    );
    let expected_sha = sha256_file(&iso_path).await?;

    let mut seeder_options = network_session_options(
        Some(&persist_dir),
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        ListenerMode::TcpOnly,
    );
    seeder_options.dht = None;
    seeder_options.disable_trackers = true;
    let default_max_pending = seeder_options
        .listen
        .as_ref()
        .map(|listen| listen.max_pending_incoming_handshake_checks)
        .unwrap_or(0);
    if let Some(listen) = seeder_options.listen.as_mut() {
        listen.max_pending_incoming_handshake_checks = max_pending;
    }
    let restore_started = Instant::now();
    let seeder = Session::new_with_opts(data_dir.clone(), seeder_options)
        .await
        .context("restored seeder session creation failed")?;
    let session_new_ms = elapsed_ms(restore_started);
    let mut restored: Vec<(usize, ManagedTorrentHandle)> =
        seeder.with_torrents(|iter| iter.map(|(id, handle)| (id, handle.clone())).collect());
    ensure!(
        restored.len() == 1,
        "expected 1 persisted torrent, found {}",
        restored.len()
    );
    let (seeder_id, seeder_handle) = restored.pop().context("missing restored torrent")?;
    wait_until_initialized(&seeder_handle, Duration::from_secs(120), "restored seeder").await?;
    let restore_ready_ms = elapsed_ms(restore_started);
    let stats_after_restore = stats_summary(&seeder_handle.stats());
    let seeder_listen = seeder
        .listen_addr()
        .context("restored seeder has no listen address")?;
    let seeder_local = local_alias(seeder_listen);

    let mut starve_tasks = Vec::new();
    for _ in 0..starve_connections {
        starve_tasks.push(tokio::spawn(async move {
            loop {
                match tokio::net::TcpStream::connect(seeder_local).await {
                    Ok(stream) => {
                        tokio::time::sleep(Duration::from_secs(8)).await;
                        drop(stream);
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                }
            }
        }));
    }
    let starve_ms = if starve_connections > 0 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        2000
    } else {
        0
    };

    let seed_result = seed_to_local(LocalSeed {
        seeder: &seeder,
        seeder_handle: &seeder_handle,
        seeder_id,
        seeder_listen,
        seeder_local,
        torrent_bytes: &torrent_bytes,
        torrent_name: &torrent_name,
        expected_sha: &expected_sha,
        leecher_dir: &leecher_dir,
        timeout,
        max_attempts: 1,
    })
    .await;
    for task in starve_tasks {
        task.abort();
    }
    stop_session(&seeder).await;

    let mut report = serde_json::Map::new();
    report.insert("librqbit_version".to_owned(), json!(librqbit::version()));
    report.insert("torrent_name".to_owned(), json!(torrent_name));
    report.insert("expected_sha256".to_owned(), json!(expected_sha));
    report.insert(
        "restore".to_owned(),
        json!({
            "session_new_ms": session_new_ms,
            "ready_ms": restore_ready_ms,
            "stats_after_restore": stats_after_restore,
            "seeder_listen_addr": seeder_listen.to_string(),
            "seeder_local_addr": seeder_local.to_string(),
        }),
    );
    report.insert(
        "starve".to_owned(),
        json!({
            "silent_connections": starve_connections,
            "waited_ms": starve_ms,
            "max_pending_incoming_handshake_checks": max_pending,
            "default_max_pending_incoming_handshake_checks": default_max_pending,
        }),
    );
    match seed_result {
        Ok(seeding) => {
            let leecher_matches = seeding
                .get("leecher_sha256_matches")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            report.insert("seeding".to_owned(), seeding);
            report.insert("ok".to_owned(), json!(leecher_matches));
            if leecher_matches {
                report.insert("failed_stage".to_owned(), Value::Null);
                report.insert("error".to_owned(), Value::Null);
            } else {
                report.insert("failed_stage".to_owned(), json!("seed_verify"));
                report.insert("error".to_owned(), json!("leecher SHA-256 did not match"));
            }
            Ok(Value::Object(report))
        }
        Err(error) => Ok(with_failure(report, "seed", &error)),
    }
}
