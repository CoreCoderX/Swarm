//! Host-side seeder + HTTP tracker/torrent server for the T0.3 Android
//! hello-torrent spike.
//!
//! The server binds only to host loopback. The Android emulator reaches it
//! through the QEMU alias `10.0.2.2`, which is why the torrent's announce URL
//! and the tracker's peer list advertise a configurable IPv4 address instead
//! of `127.0.0.1`.

use std::io::Write as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerMode, Session, create_torrent,
};
use serde_json::{Value, json};

use crate::util::{
    MIB, TestServer, elapsed_ms, expect_added, local_session_options, path_str, reset_dir,
    sha256_file, stop_session, wait_for_live, wait_until_initialized, write_pattern_file,
};

const HELLO_NAME: &str = "hello.bin";
const HELLO_SEED: u64 = 0x4845_4c4c_4f2d_5430;
const HELLO_PIECE_LEN: u32 = 256 * 1024;

fn emit(prefix: &str, value: &Value) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{prefix} {}", serde_json::to_string(value)?)?;
    stdout.flush()?;
    Ok(())
}

pub async fn run_serve(
    workdir: &Path,
    size_mib: u64,
    hold: Duration,
    advertise_host: &str,
) -> Result<Value> {
    ensure!(size_mib >= 1, "size_mib must be at least 1");
    let advertise_ip: IpAddr = advertise_host
        .parse()
        .with_context(|| format!("invalid advertise host IPv4 address: {advertise_host}"))?;
    ensure!(
        advertise_ip.is_ipv4(),
        "advertise host must be IPv4 (the test tracker emits compact IPv4 peers)"
    );

    let wd = workdir.join("serve");
    reset_dir(&wd)?;
    let seed_root = wd.join("seed");
    std::fs::create_dir_all(&seed_root)
        .with_context(|| format!("failed to create {}", seed_root.display()))?;
    let seed_path = seed_root.join(HELLO_NAME);
    let size_bytes = size_mib
        .checked_mul(MIB)
        .context("size_mib overflows u64")?;
    write_pattern_file(&seed_path, size_bytes, HELLO_SEED)?;
    let sha256 = sha256_file(&seed_path).await?;

    let server = TestServer::start().await?;
    let port = server.port();
    let tracker = format!("http://{advertise_host}:{port}/announce/hello");
    let url = format!("http://{advertise_host}:{port}/hello.torrent");

    let spawner = BlockingSpawner::new(2);
    let torrent_res = create_torrent(
        &seed_path,
        CreateTorrentOptions {
            name: None,
            trackers: vec![tracker.clone()],
            piece_length: Some(HELLO_PIECE_LEN),
        },
        &spawner,
    )
    .await
    .context("create hello torrent")?;
    let torrent = torrent_res.as_bytes()?;
    std::fs::write(wd.join("hello.torrent"), torrent.as_ref())
        .with_context(|| format!("failed to write {}", wd.join("hello.torrent").display()))?;
    server.set_file("/hello.torrent", torrent.clone())?;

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
    let advertised_peer = SocketAddr::new(advertise_ip, seeder_addr.port());
    server.set_peers("/announce/hello", vec![advertised_peer])?;

    let response = seeder
        .add_torrent(
            AddTorrent::from_bytes(torrent),
            Some(AddTorrentOptions {
                output_folder: Some(path_str(&seed_root)?),
                overwrite: true,
                disable_trackers: true,
                ..Default::default()
            }),
        )
        .await
        .context("seeder add failed")?;
    let (_id, handle) = expect_added(response)?;
    wait_until_initialized(&handle, Duration::from_secs(90), "serve seeder").await?;
    wait_for_live(&handle, Duration::from_secs(10), "serve seeder").await?;
    let stats = handle.stats();
    ensure!(
        stats.progress_bytes == stats.total_bytes,
        "seeder data incomplete: {}/{}",
        stats.progress_bytes,
        stats.total_bytes
    );

    let ready = json!({
        "ready": true,
        "url": url,
        "tracker": tracker,
        "torrent_file": path_str(&wd.join("hello.torrent"))?,
        "peer": advertised_peer.to_string(),
        "seeder_listen_addr": seeder_addr.to_string(),
        "name": HELLO_NAME,
        "size_bytes": size_bytes,
        "piece_length": HELLO_PIECE_LEN,
        "sha256": sha256,
        "pattern_seed": HELLO_SEED,
    });
    std::fs::write(wd.join("ready.json"), serde_json::to_vec_pretty(&ready)?)
        .with_context(|| format!("failed to write {}", wd.join("ready.json").display()))?;
    emit("READY", &ready)?;

    let started = Instant::now();
    let stop_file = wd.join("stop");
    let mut last_log = Instant::now();
    loop {
        if stop_file.exists() || started.elapsed() >= hold {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        if last_log.elapsed() >= Duration::from_secs(5) {
            last_log = Instant::now();
            let current = handle.stats();
            emit(
                "STATS",
                &json!({
                    "elapsed_ms": elapsed_ms(started),
                    "announces": server.announce_count("/announce/hello")?,
                    "uploaded_bytes": current.uploaded_bytes,
                    "progress_bytes": current.progress_bytes,
                    "finished": current.finished,
                }),
            )?;
        }
    }

    let final_stats = handle.stats();
    let elapsed = elapsed_ms(started);
    let report = json!({
        "ok": true,
        "url": url,
        "tracker": tracker,
        "peer": advertised_peer.to_string(),
        "size_bytes": size_bytes,
        "sha256": sha256,
        "held_ms": elapsed,
        "stopped_by_file": stop_file.exists(),
        "announces": server.announce_count("/announce/hello")?,
        "uploaded_bytes": final_stats.uploaded_bytes,
        "finished": final_stats.finished,
    });
    stop_session(&seeder).await;
    server.stop();
    Ok(report)
}
