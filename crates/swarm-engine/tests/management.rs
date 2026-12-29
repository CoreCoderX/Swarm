//! Torrent management operations added in Phase 3: preview, creation, piece
//! map, tracker editing, and per-torrent transfer limits.

#![cfg(feature = "testing")]

mod common;

use common::{WAIT, loopback_config, start_engine, u32_from};
use swarm_domain::{Bytes as DomainBytes, InfoHash, Rate, TorrentState};
use swarm_engine::testing::{
    KIB, TestSeeder, TestServer, TestingError, create_torrent_bytes, wait_for_completion,
    wait_for_progress, wait_for_state, write_pattern_file,
};
use swarm_engine::{
    AddOptions, CreateTorrentRequest, EngineError, LibrqbitEngine, PreviewOptions, RateLimits,
    TorrentEngine, TorrentSource,
};
use tempfile::TempDir;

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_preview_piece_map_trackers_and_limits_round_trip() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");

    // --- create + preview from a local folder ---
    let source_dir = workspace.path().join("source");
    std::fs::create_dir_all(source_dir.join("nested")).expect("create source dir");
    write_pattern_file(&source_dir.join("a.bin"), 64 * KIB, 11)?;
    write_pattern_file(&source_dir.join("nested").join("b.bin"), 96 * KIB, 12)?;
    let output_torrent = workspace.path().join("created.torrent");

    let download_root = workspace.path().join("downloads");
    std::fs::create_dir_all(&download_root).expect("create download root");
    let engine = start_engine(loopback_config(&download_root)).await;

    let created = engine
        .create_torrent(CreateTorrentRequest {
            path: source_dir.clone(),
            name: None,
            trackers: vec!["http://tracker.example:8080/announce".to_owned()],
            piece_length: Some(32 * 1_024),
            output_path: output_torrent.clone(),
            private: false,
        })
        .await
        .expect("create torrent");
    assert_eq!(created.total_bytes, DomainBytes::new(160 * KIB));
    assert_eq!(created.file_count, 2);
    assert_eq!(created.name, "source");
    assert!(created.output_path.exists());
    assert!(created.magnet.starts_with("magnet:?xt=urn:btih:"));
    assert!(created.magnet.contains("tracker.example"));
    assert_eq!(created.bytes.first(), Some(&b'd'));

    // Validation failures surface as typed config errors.
    let bad_piece = engine
        .create_torrent(CreateTorrentRequest {
            path: source_dir.clone(),
            name: None,
            trackers: Vec::new(),
            piece_length: Some(3_000),
            output_path: workspace.path().join("bad.torrent"),
            private: false,
        })
        .await;
    assert_eq!(
        bad_piece,
        Err(EngineError::InvalidConfig {
            field: "piece_length",
            rule: "out_of_range"
        })
    );

    let explicit_out = workspace.path().join("preview-out");
    std::fs::create_dir_all(&explicit_out).expect("create preview out");
    let preview = engine
        .preview(
            TorrentSource::TorrentFile(created.bytes.clone()),
            PreviewOptions {
                output_folder: Some(explicit_out.clone()),
                trackers: vec!["udp://extra.example:6969/announce".to_owned()],
            },
        )
        .await
        .expect("preview");
    assert_eq!(preview.info_hash, created.info_hash);
    assert_eq!(preview.name, created.name);
    assert_eq!(preview.total_bytes, DomainBytes::new(160 * KIB));
    assert_eq!(preview.files.len(), 2);
    assert!(preview.files.iter().all(|file| file.selected));
    assert!(
        preview
            .trackers
            .contains(&"udp://extra.example:6969/announce".to_owned())
    );
    assert_eq!(preview.output_folder, explicit_out);

    // --- piece map, trackers, per-torrent limits against a live seed ---
    let file_name = "manage.bin";
    let len = 256 * KIB;
    let seed_dir = workspace.path().join("seed");
    write_pattern_file(&seed_dir.join(file_name), len, 77)?;
    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("manage");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker.clone()],
        u32_from(32 * KIB),
    )
    .await?;
    let seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("manage"),
        vec![seeder.listen_addr()],
    )?;

    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions {
                rate_limits: RateLimits::new(Rate::new(1_000 * KIB), Rate::new(256 * KIB)),
                ..AddOptions::default()
            },
        )
        .await
        .expect("add");
    let info_hash: InfoHash = torrent.info_hash;
    assert_eq!(added.info_hash, info_hash);
    wait_for_completion(&engine, info_hash, WAIT, "management download").await?;

    let map = engine.piece_map(info_hash).expect("piece map");
    assert_eq!(map.piece_length, 32 * 1_024);
    let minimum_pieces = u32::try_from(len / (32 * KIB)).expect("piece count fits u32");
    assert!(map.total_pieces >= minimum_pieces);
    assert_eq!(map.pieces.len(), map.total_pieces as usize);
    // Metadata reserves one extra alignment piece beyond the payload; every
    // payload piece is present once the download completes.
    assert_eq!(map.have_count(), minimum_pieces);
    let present_pieces = map
        .pieces
        .iter()
        .map(|flag| usize::from(*flag == 1))
        .sum::<usize>();
    assert!(present_pieces >= minimum_pieces as usize);

    // Pause, then edit trackers and limits; paused state and progress persist.
    engine.pause(info_hash).await.expect("pause");
    wait_for_state(&engine, info_hash, TorrentState::Paused, WAIT, "paused").await?;
    let new_tracker = "http://tracker2.example:8080/announce".to_owned();
    engine
        .set_trackers(info_hash, vec![new_tracker.clone()])
        .await
        .expect("set trackers");
    assert_eq!(
        engine.trackers(info_hash).expect("trackers"),
        vec![new_tracker.clone()]
    );
    // Re-adding re-verifies the existing files on disk before reporting their
    // progress again.
    let stats = wait_for_progress(
        &engine,
        info_hash,
        DomainBytes::new(len),
        WAIT,
        "progress after tracker edit",
    )
    .await?
    .stats;
    assert_eq!(stats.progress_bytes, DomainBytes::new(len));
    assert_eq!(stats.state, TorrentState::Paused);
    assert_ne!(engine.summary(info_hash).expect("summary").files.len(), 0);

    let bad_tracker = engine
        .set_trackers(info_hash, vec!["ftp://bad.example/announce".to_owned()])
        .await;
    assert_eq!(
        bad_tracker,
        Err(EngineError::InvalidTracker { rule: "scheme" })
    );

    engine
        .set_torrent_rate_limits(info_hash, RateLimits::new(Rate::new(64 * KIB), Rate::ZERO))
        .await
        .expect("set per-torrent limits");
    engine
        .set_torrent_rate_limits(info_hash, RateLimits::UNLIMITED)
        .await
        .expect("clear per-torrent limits");
    let after = wait_for_progress(
        &engine,
        info_hash,
        DomainBytes::new(len),
        WAIT,
        "progress after limit edit",
    )
    .await?
    .stats;
    assert_eq!(after.progress_bytes, DomainBytes::new(len));
    assert_eq!(after.state, TorrentState::Paused);

    // Set trackers while seeding (active) keeps seeding and does not restart
    // the transfer.
    engine.resume(info_hash).await.expect("resume");
    wait_for_state(&engine, info_hash, TorrentState::Seeding, WAIT, "seeding").await?;
    engine
        .set_trackers(info_hash, vec![tracker.clone()])
        .await
        .expect("restore tracker while seeding");
    let seeding = wait_for_state(
        &engine,
        info_hash,
        TorrentState::Seeding,
        WAIT,
        "seeding after readd",
    )
    .await?;
    assert_eq!(seeding.stats.progress_bytes, DomainBytes::new(len));

    drop(seeder);
    server.stop().await;
    engine.shutdown().await.expect("shutdown");
    Ok(())
}

#[allow(clippy::expect_used)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_rejects_url_and_tracker_validation_before_network() {
    let workspace = TempDir::new().expect("temp workspace");
    let download_root = workspace.path().join("downloads");
    std::fs::create_dir_all(&download_root).expect("create download root");
    let engine: LibrqbitEngine = start_engine(loopback_config(&download_root)).await;
    let empty = PreviewOptions {
        output_folder: None,
        trackers: Vec::new(),
    };
    let invalid_url = engine
        .preview(
            TorrentSource::Url("file:///etc/passwd".to_owned()),
            empty.clone(),
        )
        .await;
    assert!(matches!(invalid_url, Err(EngineError::InvalidUrl { .. })));
    let invalid_tracker = engine
        .preview(
            TorrentSource::TorrentFile(vec![1, 2, 3]),
            PreviewOptions {
                output_folder: None,
                trackers: vec!["http://user:pass@tracker.example/announce".to_owned()],
            },
        )
        .await;
    assert!(matches!(
        invalid_tracker,
        Err(EngineError::InvalidTracker { .. })
    ));
    engine.shutdown().await.expect("shutdown");
}
