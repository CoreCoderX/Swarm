//! Disk-full write-fault injection and multi-torrent seeder helpers used by
//! the soak harness.

#![cfg(feature = "testing")]

mod common;

use common::{WAIT, loopback_config, start_engine, u32_from};
use swarm_domain::TorrentState;
use swarm_engine::testing::{
    KIB, TestSeeder, TestServer, TestingError, WriteFault, create_torrent_bytes,
    wait_for_completion, wait_for_pattern_file, wait_for_summary, write_pattern_file,
};
use swarm_engine::{AddOptions, LibrqbitEngine, TorrentEngine, TorrentSource};
use tempfile::TempDir;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_torrent_seeder_serves_every_hosted_torrent() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let server = TestServer::start().await?;
    let tracker = server.tracker_url("multi");
    let mut entries = Vec::new();
    let mut created_list = Vec::new();
    for index in 0..2_u64 {
        let seed_dir = workspace.path().join(format!("seed-{index}"));
        let file_name = format!("data-{index}.bin");
        let seed = 900 + index;
        write_pattern_file(&seed_dir.join(&file_name), 256 * KIB, seed)?;
        let created = create_torrent_bytes(
            &seed_dir,
            Some(&format!("multi-{index}")),
            vec![tracker.clone()],
            u32_from(32 * KIB),
        )
        .await?;
        entries.push((created.bytes.clone(), created.output_folder.clone()));
        created_list.push((created, file_name, seed));
    }
    let mut seeder = TestSeeder::start_many(entries, Some(u32_from(512 * KIB))).await?;
    server.set_peers(
        &TestServer::tracker_route("multi"),
        vec![seeder.listen_addr()],
    )?;

    let downloads = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&downloads)).await;
    for (created, _, _) in &created_list {
        engine
            .add(
                TorrentSource::TorrentFile(created.bytes.to_vec()),
                AddOptions::default(),
            )
            .await
            .expect("add torrent");
    }
    for (created, file_name, seed) in &created_list {
        let summary =
            wait_for_completion(&engine, created.info_hash, WAIT, "multi-torrent download").await?;
        wait_for_pattern_file(
            &summary.output_folder.join(file_name),
            256 * KIB,
            *seed,
            WAIT,
            "multi-torrent content",
        )
        .await?;
    }
    engine.shutdown().await.expect("shutdown engine");
    seeder.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn storage_write_fault_fails_torrent_and_resume_recovers_after_clear()
-> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_dir = workspace.path().join("seed").join("fault");
    write_pattern_file(&seed_dir.join("data.bin"), 512 * KIB, 4_242)?;
    let server = TestServer::start().await?;
    let tracker = server.tracker_url("fault");
    let created =
        create_torrent_bytes(&seed_dir, Some("fault"), vec![tracker], u32_from(32 * KIB)).await?;
    let mut seeder = TestSeeder::start_with_upload_limit(
        created.bytes.clone(),
        &created.output_folder,
        Some(u32_from(128 * KIB)),
    )
    .await?;
    server.set_peers(
        &TestServer::tracker_route("fault"),
        vec![seeder.listen_addr()],
    )?;

    let downloads = workspace.path().join("downloads");
    let fault = WriteFault::new();
    let engine = LibrqbitEngine::start_with_write_fault(loopback_config(&downloads), fault.clone())
        .await
        .expect("start engine with write fault");
    fault.set_active(true);
    engine
        .add(
            TorrentSource::TorrentFile(created.bytes.to_vec()),
            AddOptions::default(),
        )
        .await
        .expect("add torrent");
    let failed = wait_for_summary(
        &engine,
        created.info_hash,
        WAIT,
        "write fault failure",
        |summary| summary.stats.state == TorrentState::Failed,
    )
    .await?;
    assert_eq!(failed.stats.state, TorrentState::Failed);
    assert!(fault.is_active(), "fault stays active until cleared");
    engine
        .pause(created.info_hash)
        .await
        .expect("pausing a failed torrent is a no-op");
    assert_eq!(
        engine
            .stats(created.info_hash)
            .expect("failed stats after pause")
            .state,
        TorrentState::Failed
    );

    fault.set_active(false);
    engine
        .resume(created.info_hash)
        .await
        .expect("resume failed torrent");
    let completed =
        wait_for_completion(&engine, created.info_hash, WAIT, "recovered download").await?;
    wait_for_pattern_file(
        &completed.output_folder.join("data.bin"),
        512 * KIB,
        4_242,
        WAIT,
        "recovered content",
    )
    .await?;
    engine.shutdown().await.expect("shutdown engine");
    seeder.stop().await;
    Ok(())
}
