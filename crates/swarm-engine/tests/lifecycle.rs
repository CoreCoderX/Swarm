//! Lifecycle, limits, peer visibility, removal, and typed contract errors.

#![cfg(feature = "testing")]

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use common::{SHORT_WAIT, WAIT, loopback_config, start_engine, u32_from};
use swarm_domain::{Bytes as DomainBytes, FileIndex, InfoHash, Rate, TorrentState};
use swarm_engine::testing::{
    KIB, TestSeeder, TestServer, TestingError, create_torrent_bytes, sha256_file, verify_hash,
    wait_for_completion, wait_for_pattern_file, wait_for_progress, wait_for_state,
    wait_for_summary, write_pattern_file,
};
use swarm_engine::{
    AddOptions, EngineError, FileSelection, LibrqbitEngine, MAX_RATE_BPS, PeerConnectionKind,
    PeerState, RateLimits, TorrentEngine, TorrentSource,
};
use tempfile::TempDir;

async fn start_seeded_single_file(
    workspace: &TempDir,
    key: &str,
    file_name: &str,
    len: u64,
    seed: u64,
) -> Result<
    (
        TestServer,
        TestSeeder,
        swarm_engine::testing::CreatedTorrent,
    ),
    TestingError,
> {
    let seed_dir = workspace.path().join("seed").join(key);
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;
    let server = TestServer::start().await?;
    let tracker = server.tracker_url(key);
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker],
        u32_from(64 * KIB),
    )
    .await?;
    let seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(&TestServer::tracker_route(key), vec![seeder.listen_addr()])?;
    Ok((server, seeder, torrent))
}

#[allow(clippy::expect_used)]
async fn wait_for_live_peer(
    engine: &LibrqbitEngine,
    info_hash: InfoHash,
    expected_addr: SocketAddr,
) -> Result<(), TestingError> {
    let deadline = tokio::time::Instant::now() + SHORT_WAIT;
    loop {
        let peers = engine.peers(info_hash).expect("peer snapshot");
        if let Some(peer) = peers
            .iter()
            .find(|peer| peer.address == expected_addr.to_string() && peer.state == PeerState::Live)
        {
            assert_eq!(peer.connection, Some(PeerConnectionKind::Tcp));
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(TestingError::Timeout {
                label: "live peer observation",
                detail: format!(
                    "no live peer at {expected_addr}; observed {} peers",
                    peers.len()
                ),
            });
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pause_resume_rate_limits_stats_peers_and_trackers() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let file_name = "life.bin";
    let len = 512 * KIB;
    let seed = 501_u64;
    let (mut server, mut seeder, torrent) =
        start_seeded_single_file(&workspace, "life", file_name, len, seed).await?;

    let download_root = workspace.path().join("downloads");
    let mut config = loopback_config(&download_root);
    config.rate_limits = RateLimits::new(Rate::new(96 * KIB), Rate::ZERO);
    let engine = start_engine(config).await;
    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("throttled add succeeds");
    assert_eq!(added.info_hash, torrent.info_hash);

    wait_for_progress(
        &engine,
        torrent.info_hash,
        DomainBytes::new(32 * KIB),
        WAIT,
        "throttled initial progress",
    )
    .await?;

    let stats = engine.stats(torrent.info_hash).expect("stats");
    assert_eq!(stats.total_bytes, DomainBytes::new(len));
    assert!(stats.progress_bytes.get() >= 32 * KIB);
    assert!(stats.progress_bytes.get() < len);
    assert!(!stats.finished);
    assert_eq!(stats.ratio().hundredths(), 0);
    assert!(stats.progress().basis_points() > 0);

    wait_for_live_peer(&engine, torrent.info_hash, seeder.listen_addr()).await?;
    assert_eq!(
        engine.trackers(torrent.info_hash).expect("trackers"),
        vec![server.tracker_url("life")]
    );

    engine.pause(torrent.info_hash).await.expect("pause");
    wait_for_state(
        &engine,
        torrent.info_hash,
        TorrentState::Paused,
        SHORT_WAIT,
        "paused state",
    )
    .await?;
    engine
        .pause(torrent.info_hash)
        .await
        .expect("repeated pause is idempotent");
    let paused = engine.summary(torrent.info_hash).expect("paused summary");
    assert_eq!(paused.stats.state, TorrentState::Paused);
    assert!(!paused.stats.finished);
    let paused_peers = engine.peers(torrent.info_hash).expect("paused peers");
    assert_eq!(paused_peers.len(), 0, "paused torrent must report no peers");

    let invalid_download =
        engine.set_rate_limits(RateLimits::new(Rate::new(MAX_RATE_BPS + 1), Rate::ZERO));
    assert_eq!(
        invalid_download,
        Err(EngineError::InvalidConfig {
            field: "rate_limits.download_bps",
            rule: "out_of_range"
        })
    );
    let invalid_upload =
        engine.set_rate_limits(RateLimits::new(Rate::ZERO, Rate::new(MAX_RATE_BPS + 1)));
    assert_eq!(
        invalid_upload,
        Err(EngineError::InvalidConfig {
            field: "rate_limits.upload_bps",
            rule: "out_of_range"
        })
    );
    engine
        .set_rate_limits(RateLimits::UNLIMITED)
        .expect("raise limits");

    engine.resume(torrent.info_hash).await.expect("resume");
    let completed =
        wait_for_completion(&engine, torrent.info_hash, WAIT, "resumed download").await?;
    assert_eq!(completed.stats.state, TorrentState::Seeding);
    let output = completed.output_folder.join(file_name);
    wait_for_pattern_file(&output, len, seed, WAIT, "resumed file content").await?;
    let expected_hash = sha256_file(&torrent.output_folder.join(file_name)).await?;
    let actual_hash = sha256_file(&output).await?;
    verify_hash(file_name, &expected_hash, &actual_hash)?;

    engine
        .resume(torrent.info_hash)
        .await
        .expect("resume while live is idempotent");
    engine
        .pause(torrent.info_hash)
        .await
        .expect("pause seeding");
    wait_for_state(
        &engine,
        torrent.info_hash,
        TorrentState::Paused,
        SHORT_WAIT,
        "paused while seeding",
    )
    .await?;
    engine
        .resume(torrent.info_hash)
        .await
        .expect("resume from seeding pause");
    wait_for_state(
        &engine,
        torrent.info_hash,
        TorrentState::Seeding,
        SHORT_WAIT,
        "seeding after resume",
    )
    .await?;

    engine.shutdown().await.expect("shutdown");
    engine
        .shutdown()
        .await
        .expect("repeated shutdown is idempotent");
    seeder.stop().await;
    server.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_paused_starts_paused_then_resume_completes() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let file_name = "paused.bin";
    let len = 192 * KIB;
    let seed = 510_u64;
    let (mut server, mut seeder, torrent) =
        start_seeded_single_file(&workspace, "paused", file_name, len, seed).await?;

    let engine = start_engine(loopback_config(&workspace.path().join("downloads"))).await;
    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions {
                paused: true,
                ..AddOptions::default()
            },
        )
        .await
        .expect("paused add succeeds");
    let paused = wait_for_state(
        &engine,
        added.info_hash,
        TorrentState::Paused,
        SHORT_WAIT,
        "add paused",
    )
    .await?;
    assert_eq!(paused.stats.progress_bytes, DomainBytes::ZERO);
    assert!(!paused.stats.finished);
    assert_eq!(
        engine.stats(added.info_hash).expect("stats").state,
        TorrentState::Paused
    );

    engine
        .resume(added.info_hash)
        .await
        .expect("resume paused add");
    let completed =
        wait_for_completion(&engine, added.info_hash, WAIT, "resume after paused add").await?;
    let output = completed.output_folder.join(file_name);
    wait_for_pattern_file(&output, len, seed, WAIT, "paused-add file content").await?;

    engine.shutdown().await.expect("shutdown");
    seeder.stop().await;
    server.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_while_paused_add_is_still_checking_starts_torrent() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let file_name = "immediate.bin";
    let len = 8 * 1024 * KIB;
    let seed = 511_u64;
    let (mut server, mut seeder, torrent) =
        start_seeded_single_file(&workspace, "immediate", file_name, len, seed).await?;

    let engine = start_engine(loopback_config(&workspace.path().join("downloads"))).await;
    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions {
                paused: true,
                ..AddOptions::default()
            },
        )
        .await
        .expect("paused add succeeds");
    // Adding with `paused: true` returns while the backend is still hashing the
    // torrent for its initial check. Resuming in that window used to hand the
    // backend a peer stream that its still-running initializer dropped, leaving
    // the torrent paused forever with no tracker announces and no peers.
    assert_eq!(
        added.stats.state,
        TorrentState::Checking,
        "paused add must return while the initial check is still running"
    );
    engine
        .resume(added.info_hash)
        .await
        .expect("resume while initial check is running");
    let live = wait_for_summary(
        &engine,
        added.info_hash,
        SHORT_WAIT,
        "live after immediate resume",
        |summary| {
            matches!(
                summary.stats.state,
                TorrentState::Downloading | TorrentState::Seeding
            )
        },
    )
    .await?;
    assert_ne!(live.stats.state, TorrentState::Paused);
    let completed = wait_for_completion(
        &engine,
        added.info_hash,
        WAIT,
        "immediate resume completion",
    )
    .await?;
    assert_eq!(completed.stats.state, TorrentState::Seeding);
    let output = completed.output_folder.join(file_name);
    wait_for_pattern_file(&output, len, seed, WAIT, "immediate resume file content").await?;

    engine.shutdown().await.expect("shutdown");
    seeder.stop().await;
    server.stop().await;
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remove_keeps_or_deletes_files_and_clears_identity() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("removable");
    let files = [
        ("first.bin", 128 * KIB, 520_u64),
        ("second.bin", 96 * KIB, 521),
    ];
    for (name, len, seed) in files {
        write_pattern_file(&seed_dir.join(name), len, seed)?;
    }

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("remove");
    let torrent = create_torrent_bytes(
        &seed_dir,
        Some("removable"),
        vec![tracker],
        u32_from(64 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("remove"),
        vec![seeder.listen_addr()],
    )?;

    let engine = start_engine(loopback_config(&workspace.path().join("downloads"))).await;
    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("add succeeds");
    assert_eq!(added.info_hash, torrent.info_hash);
    let completed =
        wait_for_completion(&engine, torrent.info_hash, WAIT, "download before removal").await?;
    let output_folder = completed.output_folder.clone();
    let first_path = output_folder.join("first.bin");
    let second_path = output_folder.join("second.bin");
    wait_for_pattern_file(&first_path, files[0].1, files[0].2, WAIT, "first file").await?;
    wait_for_pattern_file(&second_path, files[1].1, files[1].2, WAIT, "second file").await?;

    engine
        .remove(torrent.info_hash, false)
        .await
        .expect("remove keeping files");
    assert_eq!(engine.list().expect("list after remove").len(), 0);
    assert_eq!(
        engine.summary(torrent.info_hash),
        Err(EngineError::TorrentNotFound {
            info_hash: torrent.info_hash
        })
    );
    assert_eq!(
        engine.pause(torrent.info_hash).await,
        Err(EngineError::TorrentNotFound {
            info_hash: torrent.info_hash
        })
    );
    assert!(first_path.exists());
    assert!(second_path.exists());

    // The same identity can be added again and re-verifies the kept data.
    engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("re-add after removal");
    wait_for_completion(&engine, torrent.info_hash, WAIT, "re-added torrent").await?;
    assert_eq!(engine.list().expect("list after re-add").len(), 1);

    engine
        .remove(torrent.info_hash, true)
        .await
        .expect("remove deleting files");
    assert_eq!(engine.list().expect("list after delete").len(), 0);
    assert!(!first_path.exists(), "first file should be deleted");
    assert!(!second_path.exists(), "second file should be deleted");
    assert_eq!(
        engine.remove(torrent.info_hash, false).await,
        Err(EngineError::TorrentNotFound {
            info_hash: torrent.info_hash
        })
    );

    engine.shutdown().await.expect("shutdown");
    seeder.stop().await;
    server.stop().await;
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_requests_and_unknown_torrents_return_typed_errors() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let mut server = TestServer::start().await?;
    let engine = start_engine(loopback_config(&workspace.path().join("downloads"))).await;
    let missing = InfoHash::from_bytes([0x42; 20]);

    assert_eq!(
        engine.summary(missing),
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.stats(missing),
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.peers(missing),
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.trackers(missing),
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.pause(missing).await,
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.resume(missing).await,
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.remove(missing, false).await,
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.force_recheck(missing).await,
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.set_file_selection(missing, FileSelection::All).await,
        Err(EngineError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        engine.open_stream(missing, FileIndex::new(0)).await.err(),
        Some(EngineError::TorrentNotFound { info_hash: missing })
    );

    let empty = engine
        .add(
            TorrentSource::TorrentFile(Vec::new()),
            AddOptions::default(),
        )
        .await;
    assert_eq!(empty, Err(EngineError::InvalidTorrent { rule: "empty" }));

    let garbage = engine
        .add(
            TorrentSource::TorrentFile(b"not a bencoded torrent".to_vec()),
            AddOptions::default(),
        )
        .await;
    assert_eq!(garbage, Err(EngineError::InvalidTorrent { rule: "decode" }));

    let bad_folder = engine
        .add(
            TorrentSource::TorrentFile(b"unused".to_vec()),
            AddOptions {
                output_folder: Some("relative/output".into()),
                ..AddOptions::default()
            },
        )
        .await;
    assert_eq!(
        bad_folder,
        Err(EngineError::InvalidOutputFolder {
            rule: "invalid_root"
        })
    );

    let bad_tracker = engine
        .add(
            TorrentSource::TorrentFile(b"unused".to_vec()),
            AddOptions {
                trackers: vec!["ftp://tracker.example/announce".to_owned()],
                ..AddOptions::default()
            },
        )
        .await;
    assert_eq!(
        bad_tracker,
        Err(EngineError::InvalidTracker { rule: "scheme" })
    );

    let empty_selection = engine
        .add(
            TorrentSource::TorrentFile(b"unused".to_vec()),
            AddOptions {
                file_selection: FileSelection::Selected(Vec::new()),
                ..AddOptions::default()
            },
        )
        .await;
    assert_eq!(
        empty_selection,
        Err(EngineError::InvalidSelection { rule: "empty" })
    );

    let duplicate_selection = engine
        .add(
            TorrentSource::TorrentFile(b"unused".to_vec()),
            AddOptions {
                file_selection: FileSelection::Selected(vec![FileIndex::new(1), FileIndex::new(1)]),
                ..AddOptions::default()
            },
        )
        .await;
    assert_eq!(
        duplicate_selection,
        Err(EngineError::InvalidSelection { rule: "duplicate" })
    );

    for (source, rule) in [
        (TorrentSource::Url(String::new()), "empty"),
        (
            TorrentSource::Url("ftp://example.invalid/file.torrent".to_owned()),
            "scheme",
        ),
        (
            TorrentSource::Url("http://user:secret@127.0.0.1/file.torrent".to_owned()),
            "credentials",
        ),
    ] {
        assert_eq!(
            engine.add(source, AddOptions::default()).await,
            Err(EngineError::InvalidUrl { rule })
        );
    }

    let missing_url = format!("{}/missing.torrent", server.base_url());
    let not_found = engine
        .add(TorrentSource::Url(missing_url), AddOptions::default())
        .await;
    assert_eq!(
        not_found,
        Err(EngineError::InvalidUrl {
            rule: "http_status"
        })
    );

    server.stop().await;
    engine.shutdown().await.expect("shutdown");
    assert_eq!(
        engine
            .add(
                TorrentSource::TorrentFile(b"unused".to_vec()),
                AddOptions::default()
            )
            .await,
        Err(EngineError::Cancelled {
            operation: swarm_engine::EngineOperation::AddTorrent
        })
    );
    assert_eq!(
        engine.set_rate_limits(RateLimits::UNLIMITED),
        Err(EngineError::Cancelled {
            operation: swarm_engine::EngineOperation::SetRateLimits
        })
    );
    Ok(())
}
