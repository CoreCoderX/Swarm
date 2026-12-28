//! Persistence, fastresume, and force-recheck repair over loopback.

#![cfg(feature = "testing")]

mod common;

use std::time::{Duration, Instant};

use common::{SHORT_WAIT, WAIT, persistent_config, start_engine, u32_from};
use swarm_domain::{Bytes as DomainBytes, FileIndex, Rate, TorrentState};
use swarm_engine::testing::{
    KIB, MIB, TestSeeder, TestServer, TestingError, create_torrent_bytes, file_matches_pattern,
    persisted_bitv_bits, sha256_file, verify_hash, wait_for_completion, wait_for_pattern_file,
    wait_for_progress, wait_for_summary, write_pattern_file, zero_file_prefix,
};
use swarm_engine::{AddOptions, FileSelection, RateLimits, TorrentEngine, TorrentSource};
use tempfile::TempDir;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn force_recheck_repairs_corrupted_file() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("recheck");
    let file_name = "recheck.bin";
    let len = 640 * KIB;
    let seed = 601_u64;
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("recheck");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker],
        u32_from(64 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("recheck"),
        vec![seeder.listen_addr()],
    )?;

    let downloads = workspace.path().join("downloads");
    let persistence = workspace.path().join("persistence");
    let engine = start_engine(persistent_config(&downloads, &persistence)).await;
    engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("add torrent");
    let completed =
        wait_for_completion(&engine, torrent.info_hash, WAIT, "initial download").await?;
    let output = completed.output_folder.join(file_name);
    wait_for_pattern_file(&output, len, seed, WAIT, "initial content").await?;
    let expected_hash = sha256_file(&seed_dir.join(file_name)).await?;
    let initial_hash = sha256_file(&output).await?;
    verify_hash(file_name, &expected_hash, &initial_hash)?;
    assert!(
        persisted_bitv_bits(&persistence)? > 0,
        "completion must persist fastresume bits"
    );

    zero_file_prefix(&output, 192 * KIB)?;
    assert!(
        !file_matches_pattern(&output, len, seed)?,
        "corrupted prefix must no longer match the deterministic pattern"
    );

    let rechecking = engine
        .force_recheck(torrent.info_hash)
        .await
        .expect("force recheck starts");
    assert_eq!(rechecking.info_hash, torrent.info_hash);
    wait_for_completion(&engine, torrent.info_hash, WAIT, "repaired download").await?;
    wait_for_pattern_file(&output, len, seed, WAIT, "repaired content").await?;
    let repaired_hash = sha256_file(&output).await?;
    verify_hash(file_name, &expected_hash, &repaired_hash)?;

    engine.shutdown().await.expect("shutdown");
    seeder.stop().await;
    server.stop().await;
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn graceful_shutdown_resumes_download_from_fastresume() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("large");
    let file_name = "large.bin";
    let piece_len = MIB;
    let total_pieces = 48_u64;
    let len = total_pieces * piece_len;
    let seed = 701_u64;
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("large");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker.clone()],
        u32_from(piece_len),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("large"),
        vec![seeder.listen_addr()],
    )?;

    let downloads = workspace.path().join("downloads");
    let persistence = workspace.path().join("persistence");
    let throttle = RateLimits::new(Rate::new(4 * MIB), Rate::ZERO);

    let mut first_config = persistent_config(&downloads, &persistence);
    first_config.rate_limits = throttle;
    let engine = start_engine(first_config).await;
    engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("add large torrent");

    let checkpoint = wait_for_progress(
        &engine,
        torrent.info_hash,
        DomainBytes::new(20 * MIB),
        Duration::from_secs(40),
        "mid-download progress",
    )
    .await?;
    assert!(!checkpoint.stats.finished);
    assert!(checkpoint.stats.progress_bytes.get() < len);

    // librqbit flushes its fastresume bitfield every 16 MiB; wait until the
    // persisted file reflects the progress actually on disk before shutting
    // down. This is the state a graceful application exit relies on.
    let bitv_deadline = Instant::now() + SHORT_WAIT;
    let saved_bits = loop {
        let bits = persisted_bitv_bits(&persistence)?;
        if bits >= 16 {
            break bits;
        }
        if Instant::now() >= bitv_deadline {
            return Err(TestingError::Timeout {
                label: "fastresume bitfield flush",
                detail: format!("persisted bitfield had {bits} pieces, expected at least 16"),
            });
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    assert!(
        saved_bits < total_pieces,
        "download completed before shutdown could be exercised: {saved_bits}/{total_pieces} pieces persisted"
    );
    let saved_bytes = saved_bits * piece_len;

    engine
        .shutdown()
        .await
        .expect("graceful shutdown mid-download");
    drop(engine);

    // Restart with the same download root and persistence directory. No add
    // call is made: the torrent must come back from session persistence.
    let mut second_config = persistent_config(&downloads, &persistence);
    second_config.rate_limits = throttle;
    let resumed = start_engine(second_config).await;
    let restored = resumed.list().expect("restored torrent list");
    assert_eq!(restored.len(), 1);
    let restored_entry = restored.first().expect("restored summary");
    assert_eq!(restored_entry.info_hash, torrent.info_hash);
    assert_eq!(restored_entry.name, file_name);
    assert_eq!(restored_entry.output_folder, downloads);
    assert_eq!(restored_entry.files.len(), 1);
    assert_eq!(
        restored_entry.files.first().map(|file| file.path.as_str()),
        Some(file_name)
    );
    assert!(
        resumed
            .trackers(torrent.info_hash)
            .expect("restored trackers")
            .contains(&tracker)
    );

    // Once initialization finishes, progress must start from the persisted
    // fastresume bits instead of restarting at zero, while still being below
    // the full torrent length.
    let restored_progress = wait_for_summary(
        &resumed,
        torrent.info_hash,
        WAIT,
        "restored progress after restart",
        |summary| {
            !matches!(summary.stats.state, TorrentState::Checking)
                && (summary.stats.progress_bytes.get() >= saved_bytes
                    || summary.stats.state == TorrentState::Failed)
        },
    )
    .await?;
    assert_ne!(restored_progress.stats.state, TorrentState::Failed);
    assert!(
        restored_progress.stats.progress_bytes.get() >= saved_bytes,
        "restored progress {} is below persisted {saved_bytes}",
        restored_progress.stats.progress_bytes.get()
    );
    assert!(
        restored_progress.stats.progress_bytes.get() < len,
        "restart resumed at {}/{len}; expected a mid-download checkpoint",
        restored_progress.stats.progress_bytes.get()
    );

    // Lift the limit so the remaining pieces download quickly, then verify
    // the final data against the deterministic pattern and SHA-256.
    resumed
        .set_rate_limits(RateLimits::UNLIMITED)
        .expect("lift restart limit");
    let completed =
        wait_for_completion(&resumed, torrent.info_hash, WAIT, "resumed completion").await?;
    assert_eq!(completed.stats.total_bytes, DomainBytes::new(len));
    let output = completed.output_folder.join(file_name);
    wait_for_pattern_file(&output, len, seed, WAIT, "resumed file content").await?;
    let expected_hash = sha256_file(&seed_dir.join(file_name)).await?;
    let actual_hash = sha256_file(&output).await?;
    verify_hash(file_name, &expected_hash, &actual_hash)?;
    assert!(persisted_bitv_bits(&persistence)? >= saved_bits);

    resumed.shutdown().await.expect("second shutdown");
    seeder.stop().await;
    server.stop().await;
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restored_torrent_preserves_file_selection() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("partial");
    let files = [
        ("one.bin", 128 * KIB, 801_u64),
        ("two.bin", 192 * KIB, 802_u64),
    ];
    for (name, len, seed) in files {
        write_pattern_file(&seed_dir.join(name), len, seed)?;
    }

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("partial");
    let torrent = create_torrent_bytes(
        &seed_dir,
        Some("partial"),
        vec![tracker],
        u32_from(32 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("partial"),
        vec![seeder.listen_addr()],
    )?;

    let downloads = workspace.path().join("downloads");
    let persistence = workspace.path().join("persistence");
    let engine = start_engine(persistent_config(&downloads, &persistence)).await;
    let options = AddOptions {
        file_selection: FileSelection::Selected(vec![FileIndex::new(0)]),
        ..AddOptions::default()
    };
    let added = engine
        .add(TorrentSource::TorrentFile(torrent.bytes.to_vec()), options)
        .await
        .expect("selective add succeeds");
    assert_eq!(added.files.iter().filter(|file| file.selected).count(), 1);
    wait_for_summary(
        &engine,
        torrent.info_hash,
        WAIT,
        "selected file completes before restart",
        |summary| summary.stats.finished,
    )
    .await?;
    engine.shutdown().await.expect("shutdown");
    drop(engine);

    let resumed = start_engine(persistent_config(&downloads, &persistence)).await;
    let summary = wait_for_summary(
        &resumed,
        torrent.info_hash,
        WAIT,
        "restored torrent leaves checking",
        |summary| !matches!(summary.stats.state, TorrentState::Checking),
    )
    .await?;
    assert_eq!(summary.files.len(), files.len());
    let selected: Vec<_> = summary.files.iter().filter(|file| file.selected).collect();
    assert_eq!(selected.len(), 1);
    assert_eq!(
        selected.first().map(|file| file.index),
        Some(FileIndex::new(0))
    );
    assert!(
        summary
            .files
            .iter()
            .filter(|file| file.index != FileIndex::new(0))
            .all(|file| !file.selected),
        "restored unselected files must keep selected = false"
    );

    resumed.shutdown().await.expect("second shutdown");
    seeder.stop().await;
    server.stop().await;
    Ok(())
}
