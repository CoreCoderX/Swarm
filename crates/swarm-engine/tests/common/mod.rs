//! Helpers shared by the engine integration tests.
//!
//! Every test runs against loopback only: DHT, local discovery, and UPnP are
//! disabled, the listener binds `127.0.0.1:0`, and the transport is plain TCP
//! so scenarios are deterministic across operating systems.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use swarm_engine::testing::TestingError;
use swarm_engine::{EngineConfig, LibrqbitEngine, ListenMode, RateLimits};

/// Generous upper bound for loopback transfers; ordinary runs finish in well
/// under a second, and this only bounds failure detection.
pub const WAIT: Duration = Duration::from_secs(45);

/// Short upper bound for state transitions that need no data transfer.
pub const SHORT_WAIT: Duration = Duration::from_secs(15);

/// Builds a loopback-only engine configuration with persistence disabled.
pub fn loopback_config(download_root: &Path) -> EngineConfig {
    let mut config = EngineConfig::new(download_root);
    config.listen_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    config.listen_mode = ListenMode::TcpOnly;
    config.enable_dht = false;
    config.enable_local_discovery = false;
    config.enable_upnp = false;
    config.rate_limits = RateLimits::UNLIMITED;
    // Loopback test servers stand in for public providers; production builds
    // never expose or set this flag.
    config.allow_private_test_network = true;
    config
}

/// Builds a loopback-only engine configuration with JSON persistence and
/// fastresume enabled in `persistence_dir`.
pub fn persistent_config(download_root: &Path, persistence_dir: &Path) -> EngineConfig {
    let mut config = loopback_config(download_root);
    config.persistence_dir = Some(persistence_dir.to_path_buf());
    config
}

/// Starts an engine session, panicking with the typed error on failure.
///
/// Integration-test helpers are outside `#[test]` items, so clippy's
/// `allow-*-in-tests` option does not cover them; setup failures fail the test
/// loudly, which is the intended harness behavior.
#[allow(clippy::expect_used)]
pub async fn start_engine(config: EngineConfig) -> LibrqbitEngine {
    LibrqbitEngine::start(config)
        .await
        .expect("engine session starts")
}

/// Converts an infallible helper's absence into a harness error.
pub fn required<T>(value: Option<T>, label: &'static str) -> Result<T, TestingError> {
    value.ok_or(TestingError::UnexpectedState {
        label,
        detail: String::from("expected value was absent"),
    })
}

/// Converts a byte count that fits `u32` (piece lengths, rates).
#[allow(clippy::expect_used)]
pub fn u32_from(value: u64) -> u32 {
    u32::try_from(value).expect("value fits in u32")
}
