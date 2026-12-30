//! End-to-end download flows over loopback: torrent file, URL, magnet, file
//! selection, and the on-demand file stream.

#![cfg(feature = "testing")]

mod common;

use std::io::SeekFrom;
use std::time::Duration;

use common::{SHORT_WAIT, WAIT, loopback_config, start_engine, u32_from};
use swarm_domain::{Bytes as DomainBytes, FileIndex, Rate};
use swarm_engine::testing::{
    KIB, MIB, TestSeeder, TestServer, TestingError, create_torrent_bytes, file_matches_pattern,
    fill_pattern, recv_event, sha256_file, verify_hash, wait_for_completion, wait_for_pattern_file,
    wait_for_summary, write_pattern_file,
};
use swarm_engine::{
    AddOptions, EngineError, EngineEvent, FileSelection, LibrqbitEngine, RateLimits, TorrentEngine,
    TorrentSource, TorrentSummary,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

const SELECT_FILES: [(&str, u64, u64); 3] = [
    ("a.bin", 256 * KIB, 301),
    ("b.bin", 384 * KIB, 302),
    ("c.bin", 128 * KIB, 303),
];

#[allow(clippy::expect_used)]
fn expected_for(path: &str) -> (u64, u64) {
    let (_, len, seed) = SELECT_FILES
        .iter()
        .find(|(name, _, _)| *name == path)
        .expect("test file is known");
    (*len, *seed)
}

#[allow(clippy::expect_used)]
async fn stop_all(engine: &LibrqbitEngine, seeder: &mut TestSeeder, server: &mut TestServer) {
    engine.shutdown().await.expect("engine shutdown");
    seeder.stop().await;
    server.stop().await;
}

async fn expect_metadata_event(
    receiver: &mut tokio::sync::broadcast::Receiver<EngineEvent>,
    summary: &TorrentSummary,
) -> Result<(), TestingError> {
    match recv_event(receiver, WAIT, "metadata resolved event").await? {
        EngineEvent::MetadataResolved {
            info_hash,
            name,
            files,
        } => {
            assert_eq!(info_hash, summary.info_hash);
            assert_eq!(name, summary.name);
            assert_eq!(files, summary.files);
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn torrent_file_add_downloads_multi_file_over_loopback_tracker() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("demo");
    let seed_files = [
        ("alpha.bin", 300 * KIB, 101_u64),
        ("nested/beta.bin", 420 * KIB, 102),
        ("gamma.bin", 180 * KIB, 103),
    ];
    for (relative, len, seed) in seed_files {
        write_pattern_file(&seed_dir.join(relative), len, seed)?;
    }

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("multi");
    let torrent = create_torrent_bytes(
        &seed_dir,
        Some("demo"),
        vec![tracker.clone()],
        u32_from(64 * KIB),
    )
    .await?;
    assert_eq!(torrent.info_hash.to_hex().len(), 40);
    assert_eq!(torrent.magnet.info_hash(), torrent.info_hash);

    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    let tracker_route = TestServer::tracker_route("multi");
    let extra_route = TestServer::tracker_route("extra");
    server.set_peers(&tracker_route, vec![seeder.listen_addr()])?;
    server.set_peers(&extra_route, vec![seeder.listen_addr()])?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    let mut events = engine.subscribe();
    let extra_tracker = server.tracker_url("extra");
    let options = AddOptions {
        trackers: vec![extra_tracker.clone()],
        ..AddOptions::default()
    };
    let added = engine
        .add(TorrentSource::TorrentFile(torrent.bytes.to_vec()), options)
        .await
        .expect("torrent add succeeds");
    assert_eq!(added.info_hash, torrent.info_hash);
    assert_eq!(added.name, "demo");
    assert_eq!(added.output_folder, download_root.join("demo"));
    assert_eq!(added.files.len(), seed_files.len());
    for file in &added.files {
        assert!(file.selected);
        assert!(file.length.get() > 0);
    }
    let expected_total: u64 = seed_files.iter().map(|(_, len, _)| *len).sum();
    assert_eq!(added.stats.total_bytes, DomainBytes::new(expected_total));

    expect_metadata_event(&mut events, &added).await?;

    let completed =
        wait_for_completion(&engine, torrent.info_hash, WAIT, "multi-file download").await?;
    assert!(completed.stats.finished);
    assert_eq!(
        completed.stats.progress_bytes,
        DomainBytes::new(expected_total)
    );
    assert!(completed.stats.progress().is_complete());
    assert_eq!(completed.stats.uploaded_bytes, DomainBytes::ZERO);

    for (relative, len, seed) in seed_files {
        let output = completed.output_folder.join(relative);
        wait_for_pattern_file(&output, len, seed, WAIT, "downloaded file content").await?;
        let expected_hash = sha256_file(&seed_dir.join(relative)).await?;
        let actual_hash = sha256_file(&output).await?;
        verify_hash(relative, &expected_hash, &actual_hash)?;
    }

    let announces = server.announce_count(&tracker_route)?;
    assert!(
        announces >= 1,
        "expected tracker announces, saw {announces}"
    );
    let trackers = engine.trackers(torrent.info_hash).expect("trackers");
    assert!(trackers.contains(&tracker));
    assert!(trackers.contains(&extra_tracker));
    assert_eq!(engine.list().expect("list").len(), 1);
    let resummary = engine.summary(torrent.info_hash).expect("summary");
    assert_eq!(resummary.info_hash, completed.info_hash);
    assert_eq!(resummary.name, completed.name);
    assert_eq!(resummary.output_folder, completed.output_folder);
    assert_eq!(resummary.files, completed.files);
    assert_eq!(resummary.stats.state, completed.stats.state);
    assert_eq!(resummary.stats.total_bytes, completed.stats.total_bytes);
    assert_eq!(
        resummary.stats.progress_bytes,
        completed.stats.progress_bytes
    );
    assert!(resummary.stats.finished);

    let duplicate = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await;
    assert_eq!(
        duplicate,
        Err(EngineError::TorrentExists {
            info_hash: torrent.info_hash
        })
    );

    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn magnet_add_resolves_metadata_emits_event_and_downloads() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "solo.bin";
    let len = 640 * KIB;
    let seed = 202_u64;
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("magnet");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker.clone()],
        u32_from(64 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    let tracker_route = TestServer::tracker_route("magnet");
    server.set_peers(&tracker_route, vec![seeder.listen_addr()])?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    let mut events = engine.subscribe();
    let added = engine
        .add(
            TorrentSource::Magnet(torrent.magnet.clone()),
            AddOptions::default(),
        )
        .await
        .expect("magnet add resolves metadata");
    assert_eq!(added.info_hash, torrent.info_hash);
    assert_eq!(added.name, file_name);
    assert_eq!(added.output_folder, download_root);
    assert_eq!(added.files.len(), 1);
    assert_eq!(
        added.files.first().map(|file| file.path.as_str()),
        Some(file_name)
    );

    expect_metadata_event(&mut events, &added).await?;

    let completed =
        wait_for_completion(&engine, torrent.info_hash, WAIT, "magnet download").await?;
    let output = completed.output_folder.join(file_name);
    wait_for_pattern_file(&output, len, seed, WAIT, "magnet downloaded file").await?;
    let expected_hash = sha256_file(&seed_dir.join(file_name)).await?;
    let actual_hash = sha256_file(&output).await?;
    verify_hash(file_name, &expected_hash, &actual_hash)?;
    assert!(server.announce_count(&tracker_route)? >= 1);
    assert!(
        engine
            .trackers(torrent.info_hash)
            .expect("trackers")
            .contains(&tracker)
    );

    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn url_add_fetches_torrent_from_http_and_verifies_download() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("url-demo");
    let seed_files = [("one.bin", 256 * KIB, 250_u64), ("two.bin", 192 * KIB, 251)];
    for (relative, len, seed) in seed_files {
        write_pattern_file(&seed_dir.join(relative), len, seed)?;
    }

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("url");
    let torrent = create_torrent_bytes(
        &seed_dir,
        Some("url-demo"),
        vec![tracker],
        u32_from(64 * KIB),
    )
    .await?;
    server.set_file("/url-demo.torrent", torrent.bytes.clone())?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("url"),
        vec![seeder.listen_addr()],
    )?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    let mut events = engine.subscribe();
    let url = format!("{}/url-demo.torrent", server.base_url());
    let added = engine
        .add(TorrentSource::Url(url), AddOptions::default())
        .await
        .expect("url add succeeds");
    assert_eq!(added.info_hash, torrent.info_hash);
    assert_eq!(added.name, "url-demo");
    assert_eq!(added.output_folder, download_root.join("url-demo"));

    expect_metadata_event(&mut events, &added).await?;

    let completed = wait_for_completion(&engine, torrent.info_hash, WAIT, "url download").await?;
    for (relative, len, seed) in seed_files {
        let output = completed.output_folder.join(relative);
        wait_for_pattern_file(&output, len, seed, WAIT, "url downloaded file").await?;
        let expected_hash = sha256_file(&seed_dir.join(relative)).await?;
        let actual_hash = sha256_file(&output).await?;
        verify_hash(relative, &expected_hash, &actual_hash)?;
    }

    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn initial_file_selection_downloads_only_the_selected_file() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("select-demo");
    for (name, len, seed) in SELECT_FILES {
        write_pattern_file(&seed_dir.join(name), len, seed)?;
    }

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("select");
    let torrent = create_torrent_bytes(
        &seed_dir,
        Some("select-demo"),
        vec![tracker],
        u32_from(32 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("select"),
        vec![seeder.listen_addr()],
    )?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    let options = AddOptions {
        file_selection: FileSelection::Selected(vec![FileIndex::new(0)]),
        ..AddOptions::default()
    };
    let added = engine
        .add(TorrentSource::TorrentFile(torrent.bytes.to_vec()), options)
        .await
        .expect("selective add succeeds");
    assert_eq!(added.files.len(), SELECT_FILES.len());
    let selected: Vec<_> = added.files.iter().filter(|file| file.selected).collect();
    assert_eq!(selected.len(), 1);
    let selected = selected.first().expect("one selected file");
    assert_eq!(selected.index, FileIndex::new(0));
    let selected_path = selected.path.as_str().to_owned();
    let (selected_len, selected_seed) = expected_for(&selected_path);

    let selected_output = added.output_folder.join(&selected_path);
    wait_for_pattern_file(
        &selected_output,
        selected_len,
        selected_seed,
        WAIT,
        "selected file content",
    )
    .await?;
    wait_for_summary(
        &engine,
        torrent.info_hash,
        SHORT_WAIT,
        "selected download completion",
        |summary| summary.stats.finished,
    )
    .await?;

    for (name, len, seed) in SELECT_FILES {
        let output = added.output_folder.join(name);
        if name == selected_path {
            assert!(file_matches_pattern(&output, len, seed)?);
        } else {
            assert!(
                !file_matches_pattern(&output, len, seed)?,
                "unselected file {name} must not contain downloaded content"
            );
        }
    }
    let expected_hash = sha256_file(&seed_dir.join(&selected_path)).await?;
    let actual_hash = sha256_file(&selected_output).await?;
    verify_hash(&selected_path, &expected_hash, &actual_hash)?;

    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_file_selection_updates_downloads_and_restores_all_files() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("select-demo");
    for (name, len, seed) in SELECT_FILES {
        write_pattern_file(&seed_dir.join(name), len, seed)?;
    }

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("select-update");
    let torrent = create_torrent_bytes(
        &seed_dir,
        Some("select-demo"),
        vec![tracker],
        u32_from(32 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("select-update"),
        vec![seeder.listen_addr()],
    )?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    let added = engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions {
                file_selection: FileSelection::Selected(vec![FileIndex::new(0)]),
                ..AddOptions::default()
            },
        )
        .await
        .expect("initial selective add succeeds");

    let first = added
        .files
        .iter()
        .find(|file| file.selected)
        .expect("initial selected file")
        .clone();
    let first_path = first.path.as_str().to_owned();
    let (first_len, first_seed) = expected_for(&first_path);
    wait_for_pattern_file(
        &added.output_folder.join(&first_path),
        first_len,
        first_seed,
        WAIT,
        "initial selected file",
    )
    .await?;
    wait_for_summary(
        &engine,
        torrent.info_hash,
        SHORT_WAIT,
        "initial selection complete",
        |summary| summary.stats.finished,
    )
    .await?;

    // Switch selection to one other file that was never selected before.
    let target = added
        .files
        .iter()
        .find(|file| file.index != first.index && file.path.as_str() != first_path)
        .expect("another file exists")
        .clone();
    let target_path = target.path.as_str().to_owned();
    let (target_len, target_seed) = expected_for(&target_path);
    engine
        .set_file_selection(
            torrent.info_hash,
            FileSelection::Selected(vec![target.index]),
        )
        .await
        .expect("selection update succeeds");
    wait_for_summary(
        &engine,
        torrent.info_hash,
        SHORT_WAIT,
        "updated selection flags",
        |summary| {
            summary
                .files
                .iter()
                .all(|file| file.selected == (file.index == target.index))
        },
    )
    .await?;
    wait_for_pattern_file(
        &added.output_folder.join(&target_path),
        target_len,
        target_seed,
        WAIT,
        "newly selected file",
    )
    .await?;
    wait_for_summary(
        &engine,
        torrent.info_hash,
        SHORT_WAIT,
        "updated selection complete",
        |summary| summary.stats.finished,
    )
    .await?;

    let untouched = added
        .files
        .iter()
        .filter(|file| file.index != first.index && file.index != target.index)
        .collect::<Vec<_>>();
    for file in &untouched {
        let path = file.path.as_str();
        let (len, seed) = expected_for(path);
        let output = added.output_folder.join(path);
        assert!(
            !file_matches_pattern(&output, len, seed)?,
            "file {path} should still be unselected"
        );
    }

    // Selecting everything downloads the remaining file and finishes.
    engine
        .set_file_selection(torrent.info_hash, FileSelection::All)
        .await
        .expect("select-all update succeeds");
    wait_for_summary(
        &engine,
        torrent.info_hash,
        SHORT_WAIT,
        "select-all flags",
        |summary| summary.files.iter().all(|file| file.selected),
    )
    .await?;
    let completed =
        wait_for_completion(&engine, torrent.info_hash, WAIT, "select-all completion").await?;
    let expected_total: u64 = SELECT_FILES.iter().map(|(_, len, _)| *len).sum();
    assert_eq!(
        completed.stats.total_bytes,
        DomainBytes::new(expected_total)
    );
    for (name, len, seed) in SELECT_FILES {
        let output = completed.output_folder.join(name);
        wait_for_pattern_file(&output, len, seed, WAIT, "final file content").await?;
        let expected_hash = sha256_file(&seed_dir.join(name)).await?;
        let actual_hash = sha256_file(&output).await?;
        verify_hash(name, &expected_hash, &actual_hash)?;
    }

    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_stream_survives_per_torrent_rate_limit_change() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "live-stream.bin";
    let len = 2 * MIB;
    let seed = 421_u64;
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("rate-limit-stream");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker],
        u32_from(64 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("rate-limit-stream"),
        vec![seeder.listen_addr()],
    )?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions {
                rate_limits: RateLimits::new(Rate::new(64 * KIB), Rate::ZERO),
                ..AddOptions::default()
            },
        )
        .await
        .expect("stream add succeeds");

    let expected_len = usize::try_from(len).expect("length fits usize");
    let mut expected = vec![0_u8; expected_len];
    fill_pattern(seed, 0, &mut expected);

    let mut stream = engine
        .open_stream(torrent.info_hash, FileIndex::new(0))
        .await
        .expect("open file stream");
    let mut first = vec![0_u8; usize::try_from(64 * KIB).expect("piece fits usize")];
    tokio::time::timeout(SHORT_WAIT, stream.read_exact(&mut first))
        .await
        .expect("first piece read within deadline")
        .expect("first piece read succeeds");
    assert_eq!(
        first.as_slice(),
        expected.get(..first.len()).expect("expected prefix")
    );

    // Raising per-torrent limits must update the live torrent in place so the
    // open stream keeps receiving pieces instead of holding a stale handle.
    engine
        .set_torrent_rate_limits(
            torrent.info_hash,
            RateLimits::new(Rate::new(8 * 1024 * KIB), Rate::ZERO),
        )
        .await
        .expect("raise per-torrent limits");

    let mut rest = Vec::new();
    tokio::time::timeout(SHORT_WAIT, stream.read_to_end(&mut rest))
        .await
        .expect("remaining pieces stream within deadline")
        .expect("remaining stream read succeeds");
    assert_eq!(first.len() + rest.len(), expected_len);
    assert_eq!(
        rest.as_slice(),
        expected.get(first.len()..).expect("expected suffix")
    );

    let completed = wait_for_completion(
        &engine,
        torrent.info_hash,
        WAIT,
        "rate-limit streamed download",
    )
    .await?;
    let output = completed.output_folder.join(file_name);
    let expected_hash = sha256_file(&seed_dir.join(file_name)).await?;
    let actual_hash = sha256_file(&output).await?;
    verify_hash(file_name, &expected_hash, &actual_hash)?;

    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_stream_reads_seeks_and_rejects_out_of_range_file() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "stream.bin";
    let len = 512 * KIB;
    let seed = 350_u64;
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("stream");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker],
        u32_from(64 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start(torrent.bytes.clone(), &torrent.output_folder).await?;
    server.set_peers(
        &TestServer::tracker_route("stream"),
        vec![seeder.listen_addr()],
    )?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("stream add succeeds");

    let mut stream = engine
        .open_stream(torrent.info_hash, FileIndex::new(0))
        .await
        .expect("open file stream");
    let mut data = Vec::new();
    let read = tokio::time::timeout(WAIT, stream.read_to_end(&mut data))
        .await
        .expect("stream read within deadline")
        .expect("stream read succeeds");
    let expected_len = usize::try_from(len).expect("length fits usize");
    assert_eq!(read, expected_len);
    assert_eq!(data.len(), expected_len);
    let mut expected = vec![0_u8; expected_len];
    fill_pattern(seed, 0, &mut expected);
    assert_eq!(data, expected);

    let offset = 100_003_u64;
    let chunk_len = 4_096_usize;
    stream
        .seek(SeekFrom::Start(offset))
        .await
        .expect("seek stream");
    let mut chunk = vec![0_u8; chunk_len];
    stream
        .read_exact(&mut chunk)
        .await
        .expect("read after seek");
    let mut expected_chunk = vec![0_u8; chunk_len];
    fill_pattern(seed, offset, &mut expected_chunk);
    assert_eq!(chunk, expected_chunk);

    let out_of_range = engine
        .open_stream(torrent.info_hash, FileIndex::new(1))
        .await;
    assert!(matches!(
        out_of_range,
        Err(EngineError::InvalidFile {
            rule: "out_of_range"
        })
    ));

    let completed =
        wait_for_completion(&engine, torrent.info_hash, WAIT, "streamed download").await?;
    let output = completed.output_folder.join(file_name);
    let expected_hash = sha256_file(&seed_dir.join(file_name)).await?;
    let actual_hash = sha256_file(&output).await?;
    verify_hash(file_name, &expected_hash, &actual_hash)?;

    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}

const SLOW_SEED_BPS: u32 = 1024 * 1024;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mp4_stream_reads_tail_index_ahead_of_read_ahead_on_slow_swarm() -> Result<(), TestingError>
{
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "episode.mp4";
    // Larger than the 32 MiB read-ahead window so the tail piece is only
    // reachable early when tail-index prioritization is active.
    let len = 33 * MIB;
    let seed = 511_u64;
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("tail-stream");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker],
        u32_from(64 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start_with_upload_limit(
        torrent.bytes.clone(),
        &torrent.output_folder,
        Some(SLOW_SEED_BPS),
    )
    .await?;
    server.set_peers(
        &TestServer::tracker_route("tail-stream"),
        vec![seeder.listen_addr()],
    )?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("tail stream add succeeds");

    let mut stream = engine
        .open_stream(torrent.info_hash, FileIndex::new(0))
        .await
        .expect("open mp4 stream");

    let head_len = 4_096;
    let mut head = vec![0_u8; head_len];
    tokio::time::timeout(SHORT_WAIT, stream.read_exact(&mut head))
        .await
        .expect("head read within deadline")
        .expect("head read succeeds");
    let mut expected_head = vec![0_u8; head_len];
    fill_pattern(seed, 0, &mut expected_head);
    assert_eq!(head, expected_head);

    let tail_offset = len - head_len as u64;
    stream
        .seek(SeekFrom::Start(tail_offset))
        .await
        .expect("seek to tail");
    let mut tail = vec![0_u8; head_len];
    // Under the 1 MiB/s upload cap, head + 1 MiB tail window takes ~1 s;
    // downloading the 32 MiB read-ahead first would take over 30 s.
    tokio::time::timeout(Duration::from_secs(15), stream.read_exact(&mut tail))
        .await
        .expect("tail read prioritized within deadline")
        .expect("tail read succeeds");
    let mut expected_tail = vec![0_u8; head_len];
    fill_pattern(seed, tail_offset, &mut expected_tail);
    assert_eq!(tail, expected_tail);

    let summary = engine.summary(torrent.info_hash).expect("summary");
    let progress = summary.stats.progress_bytes.get();
    assert!(
        progress < len / 2,
        "tail read downloaded {progress} of {len} bytes; tail index was not prioritized"
    );

    drop(stream);
    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn seek_heavy_streaming_stays_responsive_on_slow_swarm() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed");
    let file_name = "movie.mkv";
    let len = 24 * MIB;
    let seed = 733_u64;
    write_pattern_file(&seed_dir.join(file_name), len, seed)?;

    let mut server = TestServer::start().await?;
    let tracker = server.tracker_url("seek-stream");
    let torrent = create_torrent_bytes(
        &seed_dir.join(file_name),
        None,
        vec![tracker],
        u32_from(64 * KIB),
    )
    .await?;
    let mut seeder = TestSeeder::start_with_upload_limit(
        torrent.bytes.clone(),
        &torrent.output_folder,
        Some(SLOW_SEED_BPS),
    )
    .await?;
    server.set_peers(
        &TestServer::tracker_route("seek-stream"),
        vec![seeder.listen_addr()],
    )?;

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    engine
        .add(
            TorrentSource::TorrentFile(torrent.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("seek stream add succeeds");

    let mut stream = engine
        .open_stream(torrent.info_hash, FileIndex::new(0))
        .await
        .expect("open seek stream");
    let chunk_len = 4_096_usize;
    let offsets = [
        20 * MIB,
        MIB,
        12 * MIB,
        23 * MIB + 32 * KIB,
        4 * MIB,
        16 * MIB + 48 * KIB,
    ];
    for offset in offsets {
        stream
            .seek(SeekFrom::Start(offset))
            .await
            .expect("seek succeeds");
        let mut chunk = vec![0_u8; chunk_len];
        tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut chunk))
            .await
            .unwrap_or_else(|_| panic!("read at offset {offset} timed out"))
            .expect("read after seek succeeds");
        let mut expected = vec![0_u8; chunk_len];
        fill_pattern(seed, offset, &mut expected);
        assert_eq!(chunk, expected, "content mismatch at offset {offset}");
    }

    drop(stream);
    stop_all(&engine, &mut seeder, &mut server).await;
    Ok(())
}
