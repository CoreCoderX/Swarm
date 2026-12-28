//! Hostile torrent metadata must be rejected before anything is written.

#![cfg(feature = "testing")]

mod common;

use std::path::Path;

use common::{loopback_config, start_engine};
use swarm_engine::testing::{
    TestServer, TestingError, build_raw_symlink_torrent, build_raw_torrent,
    build_raw_torrent_with_components,
};
use swarm_engine::{AddOptions, EngineError, TorrentEngine, TorrentSource};
use tempfile::TempDir;
use tokio::sync::broadcast::error::TryRecvError;

#[allow(clippy::expect_used)]
fn assert_downloads_empty(path: &Path) {
    let entries = std::fs::read_dir(path)
        .expect("downloads directory is readable")
        .count();
    assert_eq!(entries, 0, "downloads directory must remain empty");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsafe_torrent_paths_are_rejected_before_any_file_is_written() -> Result<(), TestingError>
{
    let workspace = TempDir::new().expect("temp workspace");
    let downloads = workspace.path().join("downloads");
    let mut server = TestServer::start().await?;
    let engine = start_engine(loopback_config(&downloads)).await;
    let mut events = engine.subscribe();

    let traversal = build_raw_torrent("evil", &[(&["..", "escape.bin"], 64)], 16_384, &[0_u8; 20]);
    let reserved_top = build_raw_torrent("evil", &[(&["CON"], 64)], 16_384, &[0_u8; 20]);
    let reserved_nested =
        build_raw_torrent("evil", &[(&["nested", "NUL.txt"], 64)], 16_384, &[0_u8; 20]);
    let symlink = build_raw_symlink_torrent(
        "evil",
        &["link.bin"],
        &["..", "outside.bin"],
        16_384,
        &[0_u8; 20],
    );
    let invalid_encoding = build_raw_torrent_with_components(
        "evil",
        &[(&[&[b'f', 0xC3, 0x28][..]], 64)],
        16_384,
        &[0_u8; 20],
    );

    let cases: [(&str, &[u8]); 5] = [
        ("parent_traversal", traversal.as_ref()),
        ("reserved_device_name", reserved_top.as_ref()),
        ("reserved_device_name", reserved_nested.as_ref()),
        ("symlink", symlink.as_ref()),
        ("invalid_encoding", invalid_encoding.as_ref()),
    ];
    for (rule, bytes) in cases {
        let result = engine
            .add(
                TorrentSource::TorrentFile(bytes.to_vec()),
                AddOptions::default(),
            )
            .await;
        assert_eq!(
            result,
            Err(EngineError::UnsafePath { rule }),
            "torrent file case should be rejected with rule {rule}"
        );
        assert_downloads_empty(&downloads);
        assert_eq!(engine.list().expect("list").len(), 0);
    }

    // The same rejection applies to torrent bytes fetched over HTTP.
    let url = format!("{}/reserved.torrent", server.base_url());
    server.set_file("/reserved.torrent", reserved_top.clone())?;
    let url_result = engine
        .add(TorrentSource::Url(url), AddOptions::default())
        .await;
    assert_eq!(
        url_result,
        Err(EngineError::UnsafePath {
            rule: "reserved_device_name"
        })
    );
    assert_downloads_empty(&downloads);

    // Traversal would have escaped to the workspace or downloads root.
    assert!(!workspace.path().join("escape.bin").exists());
    assert!(!downloads.join("escape.bin").exists());
    assert!(!downloads.join("evil").exists());
    assert!(!workspace.path().join("outside.bin").exists());
    assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));

    engine.shutdown().await.expect("shutdown");
    server.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forged_symlink_torrent_is_rejected_over_url() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let downloads = workspace.path().join("downloads");
    let mut server = TestServer::start().await?;
    let symlink =
        build_raw_symlink_torrent("evil", &["link.bin"], &["target.bin"], 16_384, &[0_u8; 20]);
    server.set_file("/symlink.torrent", symlink)?;
    let engine = start_engine(loopback_config(&downloads)).await;

    let url = format!("{}/symlink.torrent", server.base_url());
    let result = engine
        .add(TorrentSource::Url(url), AddOptions::default())
        .await;
    assert_eq!(result, Err(EngineError::UnsafePath { rule: "symlink" }));
    assert_downloads_empty(&downloads);

    engine.shutdown().await.expect("shutdown");
    server.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn empty_and_malformed_torrent_bytes_are_rejected() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let downloads = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&downloads)).await;

    assert_eq!(
        engine
            .add(
                TorrentSource::TorrentFile(Vec::new()),
                AddOptions::default()
            )
            .await,
        Err(EngineError::InvalidTorrent { rule: "empty" })
    );
    assert_eq!(
        engine
            .add(
                TorrentSource::TorrentFile(b"d4:infod4:name9:missing".to_vec()),
                AddOptions::default()
            )
            .await,
        Err(EngineError::InvalidTorrent { rule: "decode" })
    );
    let duplicate_names = build_raw_torrent(
        "evil",
        &[(&["dup.bin"], 64), (&["dup.bin"], 64)],
        16_384,
        &[0_u8; 20],
    );
    assert_eq!(
        engine
            .add(
                TorrentSource::TorrentFile(duplicate_names.to_vec()),
                AddOptions::default()
            )
            .await,
        Err(EngineError::InvalidTorrent {
            rule: "duplicate_filenames"
        })
    );
    assert_eq!(engine.list().expect("list").len(), 0);

    engine.shutdown().await.expect("shutdown");
    Ok(())
}
