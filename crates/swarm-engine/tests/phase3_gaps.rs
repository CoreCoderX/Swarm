//! Integration coverage for the Phase 3 engine gap closures: private torrent
//! creation, per-file priority tiers (initial, runtime, persisted), per-peer
//! flags and rates, piece availability, and tracker announce status.

#![cfg(feature = "testing")]

mod common;

use std::time::{Duration, Instant};

use common::{WAIT, loopback_config, persistent_config, start_engine, u32_from};
use swarm_domain::{Bytes as DomainBytes, FileIndex};
use swarm_engine::testing::{
    KIB, TestSeeder, TestServer, TestingError, create_torrent_bytes, file_matches_pattern,
    wait_for_completion, wait_for_pattern_file, wait_for_progress, wait_for_state,
    wait_for_summary, write_pattern_file,
};
use swarm_engine::{
    AddOptions, CreateTorrentRequest, EngineError, FilePriority, FileSelection, PeerConnectionKind,
    PeerState, PreviewOptions, RateLimits, TorrentEngine, TorrentSource, TrackerAnnounceState,
};
use tempfile::TempDir;
use tokio::net::TcpListener;

/// Polls `check` until it returns `Some`, or panics with `label` after `WAIT`.
async fn wait_until<T, F>(label: &'static str, mut check: F) -> T
where
    F: FnMut() -> Option<T>,
{
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_torrent_private_flag_marks_metadata() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let source = workspace.path().join("source");
    std::fs::create_dir_all(&source).expect("source dir");
    write_pattern_file(&source.join("data.bin"), 64 * KIB, 5)?;
    let download_root = workspace.path().join("downloads");
    std::fs::create_dir_all(&download_root).expect("download root");
    let engine = start_engine(loopback_config(&download_root)).await;

    let public = engine
        .create_torrent(CreateTorrentRequest {
            path: source.clone(),
            name: Some("bundle".to_owned()),
            trackers: vec!["http://tracker.example:8080/announce".to_owned()],
            piece_length: Some(32 * 1_024),
            output_path: workspace.path().join("public.torrent"),
            private: false,
        })
        .await
        .expect("public torrent creation");
    let private = engine
        .create_torrent(CreateTorrentRequest {
            path: source,
            name: Some("bundle".to_owned()),
            trackers: vec!["http://tracker.example:8080/announce".to_owned()],
            piece_length: Some(32 * 1_024),
            output_path: workspace.path().join("private.torrent"),
            private: true,
        })
        .await
        .expect("private torrent creation");

    // BEP 27 marks the info dictionary with `private: 1`.
    assert!(
        private
            .bytes
            .windows(b"7:privatei1e".len())
            .any(|window| window == b"7:privatei1e"),
        "private torrent metadata must contain the BEP 27 flag"
    );
    assert!(
        !public
            .bytes
            .windows(b"7:privatei1e".len())
            .any(|window| window == b"7:privatei1e"),
        "non-private torrent metadata must not set the BEP 27 flag"
    );
    assert_ne!(
        private.info_hash, public.info_hash,
        "the private flag is part of the info dictionary"
    );
    let saved = std::fs::read(&private.output_path).expect("read created torrent");
    assert_eq!(saved, private.bytes);
    let preview = engine
        .preview(
            TorrentSource::TorrentFile(private.bytes.clone()),
            PreviewOptions {
                output_folder: None,
                trackers: Vec::new(),
            },
        )
        .await
        .expect("preview private torrent");
    assert_eq!(preview.info_hash, private.info_hash);
    assert_eq!(preview.name, "bundle");

    engine.shutdown().await.expect("shutdown");
    Ok(())
}

struct SeededThreeFile {
    _server: TestServer,
    _seeder: TestSeeder,
    torrent: swarm_engine::testing::CreatedTorrent,
    _workspace: TempDir,
}

async fn start_three_file_seed(
    key: &'static str,
    files: [(&'static str, u64, u64); 3],
) -> Result<SeededThreeFile, TestingError> {
    let workspace = TempDir::new().map_err(|source| TestingError::Io {
        operation: "create temp workspace",
        source,
    })?;
    let seed_dir = workspace.path().join("seed").join("prio");
    for (name, len, seed) in files {
        write_pattern_file(&seed_dir.join(name), len, seed)?;
    }
    let server = TestServer::start().await?;
    let tracker = server.tracker_url(key);
    let torrent =
        create_torrent_bytes(&seed_dir, Some("prio"), vec![tracker], u32_from(32 * KIB)).await?;
    let seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(&TestServer::tracker_route(key), vec![seeder.listen_addr()])?;
    Ok(SeededThreeFile {
        _server: server,
        _seeder: seeder,
        torrent,
        _workspace: workspace,
    })
}

#[allow(clippy::expect_used)]
fn priority_for(files: &[swarm_engine::TorrentFile], path: &str) -> FileIndex {
    files
        .iter()
        .find(|file| file.path.as_str() == path)
        .expect("preview contains the requested file")
        .index
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn file_priority_tiers_select_order_update_and_persist() -> Result<(), TestingError> {
    let files = [
        ("high.bin", 64 * KIB, 11_u64),
        ("skip.bin", 64 * KIB, 12),
        ("low.bin", 64 * KIB, 13),
    ];
    let seeded = start_three_file_seed("prio", files).await?;
    let workspace = TempDir::new().expect("engine workspace");
    let download_root = workspace.path().join("downloads");
    let persistence = workspace.path().join("persistence");
    std::fs::create_dir_all(&download_root).expect("download root");
    let engine = start_engine(persistent_config(&download_root, &persistence)).await;

    let preview = engine
        .preview(
            TorrentSource::TorrentFile(seeded.torrent.bytes.to_vec()),
            PreviewOptions {
                output_folder: None,
                trackers: Vec::new(),
            },
        )
        .await
        .expect("preview");
    assert_eq!(preview.files.len(), 3);
    let high = priority_for(&preview.files, "high.bin");
    let skip = priority_for(&preview.files, "skip.bin");
    let low = priority_for(&preview.files, "low.bin");
    let mut initial = vec![FilePriority::Normal; 3];
    if let Some(slot) = initial.get_mut(high.as_usize()) {
        *slot = FilePriority::High;
    }
    if let Some(slot) = initial.get_mut(skip.as_usize()) {
        *slot = FilePriority::Skip;
    }
    if let Some(slot) = initial.get_mut(low.as_usize()) {
        *slot = FilePriority::Low;
    }

    // Explicit selection and priority tiers are mutually exclusive.
    let conflict = engine
        .add(
            TorrentSource::TorrentFile(seeded.torrent.bytes.to_vec()),
            AddOptions {
                file_selection: FileSelection::Selected(vec![FileIndex::new(0)]),
                file_priorities: Some(initial.clone()),
                ..AddOptions::default()
            },
        )
        .await;
    assert_eq!(
        conflict,
        Err(EngineError::InvalidSelection {
            rule: "priority_conflict"
        })
    );
    // The tier count must match the torrent's file count.
    let wrong_count = engine
        .add(
            TorrentSource::TorrentFile(seeded.torrent.bytes.to_vec()),
            AddOptions {
                file_priorities: Some(vec![FilePriority::Normal]),
                ..AddOptions::default()
            },
        )
        .await;
    assert_eq!(
        wrong_count,
        Err(EngineError::InvalidSelection {
            rule: "priority_count"
        })
    );

    let added = engine
        .add(
            TorrentSource::TorrentFile(seeded.torrent.bytes.to_vec()),
            AddOptions {
                file_priorities: Some(initial.clone()),
                ..AddOptions::default()
            },
        )
        .await
        .expect("add with priorities");
    let info_hash = seeded.torrent.info_hash;
    let by_path = |summary: &swarm_engine::TorrentSummary, path: &str| {
        let file = summary
            .files
            .iter()
            .find(|file| file.path.as_str() == path)
            .expect("file exists");
        (file.priority, file.selected)
    };
    assert_eq!(by_path(&added, "high.bin"), (FilePriority::High, true));
    assert_eq!(by_path(&added, "skip.bin"), (FilePriority::Skip, false));
    assert_eq!(by_path(&added, "low.bin"), (FilePriority::Low, true));
    assert_eq!(
        added.stats.total_bytes,
        DomainBytes::new(128 * KIB),
        "skipped files are excluded from the selected total"
    );

    let completed = wait_for_completion(&engine, info_hash, WAIT, "priority tier download").await?;
    assert_eq!(completed.stats.progress_bytes, DomainBytes::new(128 * KIB));
    assert!(completed.stats.finished);
    let output = completed.output_folder.clone();
    wait_for_pattern_file(&output.join("high.bin"), 64 * KIB, 11, WAIT, "high file").await?;
    wait_for_pattern_file(&output.join("low.bin"), 64 * KIB, 13, WAIT, "low file").await?;
    assert!(
        !file_matches_pattern(&output.join("skip.bin"), 64 * KIB, 12)?,
        "skipped file must not contain downloaded content"
    );
    assert!(
        completed.stats.downloaded_bytes.get() >= 128 * KIB,
        "downloaded bytes cover the selected files"
    );

    // Pausing, rechecking, and resuming keeps the tiers and the cumulative
    // download counter.
    engine.pause(info_hash).await.expect("pause");
    wait_for_state(
        &engine,
        info_hash,
        swarm_domain::TorrentState::Paused,
        WAIT,
        "paused",
    )
    .await?;
    let paused = engine.stats(info_hash).expect("paused stats");
    let rechecked = engine.force_recheck(info_hash).await.expect("recheck");
    assert_eq!(rechecked.files.len(), 3);
    let rechecked = wait_for_summary(&engine, info_hash, WAIT, "recheck finishes", |summary| {
        !matches!(summary.stats.state, swarm_domain::TorrentState::Checking)
    })
    .await?;
    assert_eq!(by_path(&rechecked, "high.bin"), (FilePriority::High, true));
    assert_eq!(by_path(&rechecked, "skip.bin"), (FilePriority::Skip, false));
    assert_eq!(by_path(&rechecked, "low.bin"), (FilePriority::Low, true));
    assert_eq!(
        rechecked.stats.downloaded_bytes, paused.downloaded_bytes,
        "recheck preserves cumulative downloaded bytes"
    );

    // Runtime priority updates while paused change selection, survive a
    // restart, and select the previously skipped file when resumed.
    let mut updated = vec![FilePriority::Normal; 3];
    if let Some(slot) = updated.get_mut(high.as_usize()) {
        *slot = FilePriority::Skip;
    }
    if let Some(slot) = updated.get_mut(skip.as_usize()) {
        *slot = FilePriority::Normal;
    }
    if let Some(slot) = updated.get_mut(low.as_usize()) {
        *slot = FilePriority::Low;
    }
    let wrong_runtime_count = engine
        .set_file_priorities(info_hash, vec![FilePriority::Normal])
        .await;
    assert_eq!(
        wrong_runtime_count,
        Err(EngineError::InvalidSelection {
            rule: "priority_count"
        })
    );
    engine
        .set_file_priorities(info_hash, updated.clone())
        .await
        .expect("runtime priority update");
    let after_update = engine.summary(info_hash).expect("summary after update");
    assert_eq!(
        by_path(&after_update, "high.bin"),
        (FilePriority::Skip, false)
    );
    assert_eq!(
        by_path(&after_update, "skip.bin"),
        (FilePriority::Normal, true)
    );
    assert_eq!(by_path(&after_update, "low.bin"), (FilePriority::Low, true));
    assert_eq!(
        after_update.stats.total_bytes,
        DomainBytes::new(128 * KIB),
        "the newly selected file replaces the deselected one"
    );

    engine.shutdown().await.expect("first shutdown");
    drop(engine);
    let resumed = start_engine(persistent_config(&download_root, &persistence)).await;
    let restored = wait_for_summary(
        &resumed,
        info_hash,
        WAIT,
        "restored priorities",
        |summary| !matches!(summary.stats.state, swarm_domain::TorrentState::Checking),
    )
    .await?;
    assert_eq!(by_path(&restored, "high.bin"), (FilePriority::Skip, false));
    assert_eq!(by_path(&restored, "skip.bin"), (FilePriority::Normal, true));
    assert_eq!(by_path(&restored, "low.bin"), (FilePriority::Low, true));
    assert_eq!(restored.stats.total_bytes, DomainBytes::new(128 * KIB));
    assert_eq!(
        restored.stats.state,
        swarm_domain::TorrentState::Paused,
        "the paused state survives a restart"
    );

    resumed.resume(info_hash).await.expect("resume restored");
    wait_for_completion(&resumed, info_hash, WAIT, "download of newly selected file").await?;
    wait_for_pattern_file(
        &output.join("skip.bin"),
        64 * KIB,
        12,
        WAIT,
        "skip file now selected",
    )
    .await?;

    // Live runtime updates are reflected immediately in summaries.
    let live_update = vec![FilePriority::Normal; 3];
    resumed
        .set_file_priorities(info_hash, live_update)
        .await
        .expect("live priority update");
    let live_summary = resumed.summary(info_hash).expect("live summary");
    assert_eq!(
        by_path(&live_summary, "high.bin"),
        (FilePriority::Normal, true)
    );
    assert_eq!(
        by_path(&live_summary, "skip.bin"),
        (FilePriority::Normal, true)
    );
    assert_eq!(
        by_path(&live_summary, "low.bin"),
        (FilePriority::Normal, true)
    );

    resumed.shutdown().await.expect("second shutdown");
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skipped_file_sharing_a_boundary_piece_keeps_progress_consistent()
-> Result<(), TestingError> {
    // 32 KiB pieces: high.bin (70 KiB) and low.bin (52 KiB) overlap every one
    // of the five pieces, while the skipped 10 KiB file shares piece 2. The
    // selected piece coverage (132 KiB) is larger than the selected file total
    // (122 KiB), so piece-granular progress must not leak into the report.
    let seeded = start_three_file_seed(
        "shared-piece",
        [
            ("high.bin", 70 * KIB, 21),
            ("skip.bin", 10 * KIB, 22),
            ("low.bin", 52 * KIB, 23),
        ],
    )
    .await?;
    let workspace = TempDir::new().expect("engine workspace");
    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    let preview = engine
        .preview(
            TorrentSource::TorrentFile(seeded.torrent.bytes.to_vec()),
            PreviewOptions {
                output_folder: None,
                trackers: Vec::new(),
            },
        )
        .await
        .expect("preview");
    // `walkdir` order depends on the host filesystem (directory index order
    // differs across NTFS, ext4 and APFS), so skip the last file in metadata
    // order. That guarantees the skipped file's bytes are covered only partly
    // by the selected pieces, while the last selected piece still includes a
    // non-empty skipped tail.
    let last_index = preview
        .files
        .iter()
        .map(|file| file.index.as_usize())
        .max()
        .ok_or(TestingError::UnexpectedState {
            label: "boundary preview files",
            detail: String::from("preview has no files"),
        })?;
    let mut priorities = vec![FilePriority::Normal; preview.files.len()];
    let mut skipped_path = None;
    let mut selected_bytes = 0_u64;
    for file in &preview.files {
        let priority = if file.index.as_usize() == last_index {
            skipped_path = Some(file.path.as_str().to_owned());
            FilePriority::Skip
        } else {
            selected_bytes += file.length.get();
            match file.path.as_str() {
                "high.bin" => FilePriority::High,
                "low.bin" => FilePriority::Low,
                other => {
                    return Err(TestingError::UnexpectedState {
                        label: "boundary preview file",
                        detail: format!("unexpected selected file {other}"),
                    });
                }
            }
        };
        if let Some(slot) = priorities.get_mut(file.index.as_usize()) {
            *slot = priority;
        }
    }
    let skipped_name = skipped_path.ok_or(TestingError::UnexpectedState {
        label: "boundary skipped file",
        detail: String::from("preview has no skipped file"),
    })?;
    let added = engine
        .add(
            TorrentSource::TorrentFile(seeded.torrent.bytes.to_vec()),
            AddOptions {
                file_priorities: Some(priorities),
                ..AddOptions::default()
            },
        )
        .await
        .expect("add with shared boundary piece");
    assert_eq!(added.stats.total_bytes, DomainBytes::new(selected_bytes));
    let info_hash = seeded.torrent.info_hash;
    let completed =
        wait_for_completion(&engine, info_hash, WAIT, "shared boundary download").await?;
    assert!(completed.stats.finished);
    assert_eq!(
        completed.stats.total_bytes,
        DomainBytes::new(selected_bytes)
    );
    assert_eq!(
        completed.stats.progress_bytes,
        DomainBytes::new(selected_bytes),
        "progress counts only bytes of selected files, not the skipped tail of a shared piece"
    );
    assert_eq!(completed.stats.progress().basis_points(), 10_000);
    assert!(
        completed.stats.downloaded_bytes.get() > selected_bytes,
        "the selected boundary piece transfers skipped tail bytes too"
    );
    let output = completed.output_folder.clone();
    wait_for_pattern_file(&output.join("high.bin"), 70 * KIB, 21, WAIT, "high file").await?;
    wait_for_pattern_file(&output.join("low.bin"), 52 * KIB, 23, WAIT, "low file").await?;
    let (skipped_len, skipped_seed) = match skipped_name.as_str() {
        "high.bin" => (70 * KIB, 21),
        "skip.bin" => (10 * KIB, 22),
        "low.bin" => (52 * KIB, 23),
        other => {
            return Err(TestingError::UnexpectedState {
                label: "boundary skipped file",
                detail: format!("unexpected skipped file {other}"),
            });
        }
    };
    assert!(
        !file_matches_pattern(&output.join(&skipped_name), skipped_len, skipped_seed)?,
        "skipped file sharing a boundary piece must not contain the whole downloaded file"
    );
    engine.shutdown().await.expect("shutdown");
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn peer_flags_rates_and_piece_availability_are_reported() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "peer.bin";
    // 912 KiB at 32 KiB pieces is 29 pieces, deliberately not a multiple of 8
    // so the peer bitfield carries padding bits past the last piece.
    let len = 912 * KIB;
    let seed = 901_u64;
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;
    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("peer-gap");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker],
        u32_from(32 * KIB),
    )
    .await?;
    let seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("peer-gap"),
        vec![seeder.listen_addr()],
    )?;

    let download_root = workspace.path().join("downloads");
    let mut config = loopback_config(&download_root);
    config.rate_limits =
        RateLimits::new(swarm_domain::Rate::new(96 * KIB), swarm_domain::Rate::ZERO);
    let engine = start_engine(config).await;
    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("add throttled download");
    let info_hash = torrent.info_hash;
    assert_eq!(added.info_hash, info_hash);
    wait_for_progress(
        &engine,
        info_hash,
        DomainBytes::new(32 * KIB),
        WAIT,
        "initial progress",
    )
    .await?;

    // Piece availability counts connected peers advertising each piece.
    let map = engine.piece_map(info_hash).expect("piece map");
    assert_eq!(map.availability.len(), map.pieces.len());
    assert_eq!(map.pieces.len(), map.total_pieces as usize);
    assert!(
        map.availability.iter().any(|count| *count >= 1),
        "the connected seeder advertises pieces: {:?}",
        map.availability
    );
    assert!(
        map.availability.iter().all(|count| *count <= 1),
        "only one peer is connected: {:?}",
        map.availability
    );
    assert!(map.pieces.contains(&1));

    let live_peer = wait_until("live seeder peer with unchoked flags and rate", || {
        let peers = engine.peers(info_hash).ok()?;
        let peer = peers
            .iter()
            .find(|peer| peer.address == seeder.listen_addr().to_string())?;
        if peer.state != PeerState::Live || peer.peer_choking || peer.download_speed_bps.get() == 0
        {
            return None;
        }
        Some(peer.clone())
    })
    .await;
    assert_eq!(live_peer.connection, Some(PeerConnectionKind::Tcp));
    assert!(!live_peer.incoming, "outbound peer connection");
    assert!(
        live_peer.seeder,
        "the test seeder advertises the complete torrent"
    );
    assert_eq!(live_peer.pieces_total, map.total_pieces);
    assert!(live_peer.pieces_have > 0);
    assert!(live_peer.pieces_have <= live_peer.pieces_total);
    assert!(!live_peer.am_choking, "the client never chokes peers");
    assert!(
        live_peer.am_interested,
        "the client is interested in a downloading peer"
    );
    assert!(
        !live_peer.peer_interested,
        "a complete seeder is not interested in a partial leecher"
    );
    assert!(live_peer.downloaded_bytes.get() > 0);
    assert!(
        live_peer.download_speed_bps.get() > 0,
        "successive snapshots derive a per-peer download rate"
    );
    assert_eq!(
        live_peer.upload_speed_bps.get(),
        0,
        "a leecher does not upload to its seeder"
    );

    engine.pause(info_hash).await.expect("pause");
    wait_for_state(
        &engine,
        info_hash,
        swarm_domain::TorrentState::Paused,
        WAIT,
        "paused",
    )
    .await?;
    assert!(
        engine.peers(info_hash).expect("paused peers").is_empty(),
        "paused torrents report no live peers"
    );
    assert_eq!(
        engine
            .piece_map(info_hash)
            .expect("paused piece map")
            .availability
            .iter()
            .filter(|count| **count > 0)
            .count(),
        0,
        "paused torrents have no live peers advertising pieces"
    );

    engine.shutdown().await.expect("shutdown");
    server.stop().await;
    drop(seeder);
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tracker_status_reports_working_errors_and_resets_on_edit() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "status.bin";
    write_pattern_file(&seed_dir.join(file_name), 256 * KIB, 651)?;
    let mut server = TestServer::start().await?;
    let good_tracker = server.tracker_url("status");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![good_tracker.clone()],
        u32_from(32 * KIB),
    )
    .await?;
    let seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("status"),
        vec![seeder.listen_addr()],
    )?;
    // Reserve an ephemeral loopback port and drop its listener so connects to
    // the tracker URL are refused immediately.
    let closed_listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind ephemeral port");
    let closed_port = closed_listener.local_addr().expect("listener addr").port();
    drop(closed_listener);
    let bad_tracker = format!("http://127.0.0.1:{closed_port}/announce");

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions {
                trackers: vec![bad_tracker.clone()],
                ..AddOptions::default()
            },
        )
        .await
        .expect("add with trackers");
    let info_hash = torrent.info_hash;
    assert_eq!(added.info_hash, info_hash);
    assert_eq!(engine.trackers(info_hash).expect("trackers"), {
        let mut trackers = vec![good_tracker.clone(), bad_tracker.clone()];
        trackers.sort();
        trackers
    });

    let statuses = wait_until("working and error tracker statuses", || {
        let statuses = engine.tracker_statuses(info_hash).ok()?;
        let good = statuses
            .iter()
            .find(|status| status.url == good_tracker)
            .cloned()?;
        let bad = statuses
            .iter()
            .find(|status| status.url == bad_tracker)
            .cloned()?;
        if good.state != TrackerAnnounceState::Working || bad.state != TrackerAnnounceState::Error {
            return None;
        }
        Some((good, bad))
    })
    .await;
    assert_eq!(statuses.0.state, TrackerAnnounceState::Working);
    assert_eq!(statuses.0.message, None);
    assert!(statuses.0.updated_at_ms > 0);
    assert_eq!(statuses.1.state, TrackerAnnounceState::Error);
    let message = statuses.1.message.as_deref().unwrap_or_default();
    assert!(
        !message.is_empty() && message.len() <= 240,
        "error messages are stable, sanitized tokens: {message:?}"
    );
    assert!(statuses.1.updated_at_ms > 0);

    // Replacing trackers resets status entries for the new configuration.
    engine
        .set_trackers(info_hash, vec![good_tracker.clone()])
        .await
        .expect("rewrite trackers");
    assert_eq!(
        engine.trackers(info_hash).expect("trackers after edit"),
        vec![good_tracker.clone()]
    );
    let edited = wait_until("working status after tracker edit", || {
        let statuses = engine.tracker_statuses(info_hash).ok()?;
        if statuses.len() != 1 {
            return None;
        }
        let good = statuses.first()?;
        (good.url == good_tracker && good.state == TrackerAnnounceState::Working)
            .then(|| good.clone())
    })
    .await;
    assert_eq!(edited.message, None);

    engine.shutdown().await.expect("shutdown");
    server.stop().await;
    drop(seeder);

    // Status queries on unknown torrents surface the typed error.
    let engine = start_engine(loopback_config(&download_root)).await;
    assert_eq!(
        engine.tracker_statuses(torrent.info_hash),
        Err(EngineError::TorrentNotFound {
            info_hash: torrent.info_hash
        })
    );
    engine.shutdown().await.expect("shutdown second engine");
    Ok(())
}
