//! Real-engine Phase 3 lifecycle: add, download, pause, resume, restart, seed
//! to a ratio goal, and remove with data on loopback.
//!
//! Runs the production `Core` actor over `LibrqbitEngine` and `SqliteStore`.
//! The seeder and tracker are the strict loopback test helpers from
//! `swarm-engine`; no network access is required.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swarm_core::{
    AddTorrentRequest, Core, CoreOptions, MobileConditions, SeedGoal, SystemClock, TorrentSnapshot,
    TorrentSource,
};
use swarm_domain::{InfoHash, Ratio, TorrentState};
use swarm_engine::testing::{
    TestSeeder, TestServer, create_torrent_bytes, wait_for_completion, wait_for_pattern_file,
    write_pattern_file,
};
use swarm_engine::{
    AddOptions, EngineConfig, LibrqbitEngine, ListenMode, RateLimits, TorrentEngine,
};
use swarm_store::{SqliteStore, Store};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(45);
const POLL: Duration = Duration::from_millis(40);

fn loopback_config(download_root: &Path, persistence_dir: Option<&Path>) -> EngineConfig {
    let mut config = EngineConfig::new(download_root);
    config.listen_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    config.listen_mode = ListenMode::TcpOnly;
    config.enable_dht = false;
    config.enable_local_discovery = false;
    config.enable_upnp = false;
    config.rate_limits = RateLimits::UNLIMITED;
    config.persistence_dir = persistence_dir.map(Path::to_path_buf);
    config
}

#[allow(clippy::expect_used)]
async fn wait_for_core_state<F>(
    core: &Core,
    info_hash: InfoHash,
    label: &str,
    predicate: F,
) -> TorrentSnapshot
where
    F: Fn(&TorrentSnapshot) -> bool,
{
    let deadline = Instant::now() + WAIT;
    loop {
        let snapshots = core.sample().await.expect("core sample succeeds");
        if let Some(snapshot) = snapshots
            .into_iter()
            .find(|snapshot| snapshot.info_hash == info_hash)
            && predicate(&snapshot)
        {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {label}; last snapshot: {:?}",
            core.snapshot(info_hash).await
        );
        tokio::time::sleep(POLL).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::too_many_lines)]
async fn add_download_pause_resume_restart_seed_to_ratio_and_remove_with_data() {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "payload.bin";
    let file_len = 256 * 1024;
    let file_seed = 4_242;
    write_pattern_file(&seed_dir.join(file_name), file_len, file_seed).expect("write seed file");

    let mut server = TestServer::start().await.expect("tracker server");
    let tracker = server.tracker_url("phase3");
    let tracker_route = TestServer::tracker_route("phase3");
    let torrent = create_torrent_bytes(&seed_dir.join(file_name), None, vec![tracker], 16 * 1024)
        .await
        .expect("create torrent");
    let info_hash: InfoHash = torrent.info_hash;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder)
        .await
        .expect("seeder starts");
    server
        .set_peers(&tracker_route, vec![seeder.listen_addr()])
        .expect("tracker peers");

    let download_root = workspace.path().join("downloads");
    std::fs::create_dir_all(&download_root).expect("download root");
    let db_path = workspace.path().join("swarm.sqlite3");
    let persistence_dir = workspace.path().join("persistence");
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open(&db_path).await.expect("store"));
    let engine: Arc<LibrqbitEngine> = Arc::new(
        LibrqbitEngine::start(loopback_config(&download_root, Some(&persistence_dir)))
            .await
            .expect("engine starts"),
    );
    let clock = Arc::new(SystemClock::new());
    let (core, report) = Core::start(
        engine.clone(),
        Arc::clone(&store),
        clock.clone(),
        CoreOptions {
            sample_interval: None,
        },
    )
    .await
    .expect("core starts");
    assert_eq!(report.restored.len(), 0);
    // This test models a desktop/loopback core with no mobile transfer gate;
    // the fail-closed default would otherwise pause transfers on unknown
    // storage.
    core.set_transfer_conditions(MobileConditions::unrestricted())
        .await
        .expect("test transfer conditions");

    // --- add + download ---
    let added = core
        .add(AddTorrentRequest::new(TorrentSource::TorrentFile(
            torrent.bytes.to_vec(),
        )))
        .await
        .expect("add torrent");
    assert_eq!(added.info_hash, info_hash);
    assert_eq!(added.name, file_name);

    let completed = wait_for_core_state(&core, info_hash, "download completion", |snapshot| {
        snapshot.stats.finished
            && snapshot.stats.progress_bytes.get() == snapshot.stats.total_bytes.get()
            && snapshot.state != TorrentState::Failed
    })
    .await;
    assert_eq!(completed.stats.progress_bytes.get(), file_len);
    let output_folder = completed.output_folder.clone();
    wait_for_pattern_file(
        &output_folder.join(file_name),
        file_len,
        file_seed,
        WAIT,
        "downloaded payload",
    )
    .await
    .expect("downloaded file matches seed");

    // --- pause + resume ---
    let paused = core.pause(info_hash).await.expect("pause");
    assert_eq!(paused.state, TorrentState::Paused);
    let resumed = core.resume(info_hash).await.expect("resume");
    assert_ne!(resumed.state, TorrentState::Paused);
    wait_for_core_state(&core, info_hash, "seeding after resume", |snapshot| {
        snapshot.state == TorrentState::Seeding
    })
    .await;

    // --- seed to a ratio goal override ---
    let goal = SeedGoal {
        ratio: Some(Ratio::from_hundredths(100).expect("ratio")),
        time_minutes: None,
        action: swarm_core::SeedGoalAction::Pause,
    };
    let with_goal = core
        .set_seed_goal(info_hash, Some(goal))
        .await
        .expect("seed goal override");
    assert_eq!(with_goal.seed_goal, goal);

    // Point the tracker at the Swarm engine so a second leecher downloads
    // from it and grows the upload ratio.
    let core_addr: SocketAddr = engine.listen_addr().expect("engine listens");
    server
        .set_peers(&tracker_route, vec![core_addr])
        .expect("tracker points at core");
    let leech_root = workspace.path().join("leech");
    std::fs::create_dir_all(&leech_root).expect("leech root");
    seeder.stop().await;
    let leecher = LibrqbitEngine::start(loopback_config(&leech_root, None))
        .await
        .expect("leecher starts");
    let leecher_added = leecher
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("leecher adds");
    assert_eq!(leecher_added.info_hash, info_hash);
    let leech_completed = wait_for_completion(&leecher, info_hash, WAIT, "leecher download")
        .await
        .expect("leecher completes");
    wait_for_pattern_file(
        &leech_completed.output_folder.join(file_name),
        file_len,
        file_seed,
        WAIT,
        "leecher payload",
    )
    .await
    .expect("leecher file matches");
    let goal_snapshot = wait_for_core_state(&core, info_hash, "ratio goal reached", |snapshot| {
        snapshot.seed_goal_reached && snapshot.state == TorrentState::Paused
    })
    .await;
    assert_eq!(goal_snapshot.stats.state, TorrentState::Paused);
    assert!(
        goal_snapshot.stats.uploaded_bytes.get() >= file_len,
        "uploaded={} progress={} goal={:?}",
        goal_snapshot.stats.uploaded_bytes.get(),
        goal_snapshot.stats.progress_bytes.get(),
        goal_snapshot.seed_goal
    );
    leecher.shutdown().await.expect("leecher shutdown");
    server.stop().await;

    // --- restart the app (fresh engine + store handle + core) ---
    core.shutdown().await.expect("core shutdown");
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open(&db_path).await.expect("reopen store"));
    let engine: Arc<LibrqbitEngine> = Arc::new(
        LibrqbitEngine::start(loopback_config(&download_root, Some(&persistence_dir)))
            .await
            .expect("engine restarts"),
    );
    let (restarted, report) = Core::start(
        engine.clone(),
        Arc::clone(&store),
        clock,
        CoreOptions {
            sample_interval: None,
        },
    )
    .await
    .expect("core restarts");
    assert_eq!(report.restored, vec![info_hash]);
    restarted
        .set_transfer_conditions(MobileConditions::unrestricted())
        .await
        .expect("test transfer conditions after restart");
    let restored = restarted
        .snapshot(info_hash)
        .await
        .expect("restored snapshot");
    assert_eq!(restored.seed_goal, goal);
    assert_eq!(restored.output_folder, output_folder);

    // --- remove with data ---
    restarted
        .remove(info_hash, true)
        .await
        .expect("remove with data");
    assert_eq!(restarted.list().await.expect("list").len(), 0);
    assert_eq!(store.list_torrents().await.expect("store list").len(), 0);
    let deadline = Instant::now() + Duration::from_secs(10);
    while output_folder.join(file_name).exists() {
        assert!(
            Instant::now() < deadline,
            "downloaded file was not deleted by remove"
        );
        tokio::time::sleep(POLL).await;
    }
    restarted.shutdown().await.expect("shutdown restarted");
}
