//! T9.3 soak and chaos harness.
//!
//! `swarm-cli soak` builds a synthetic loopback swarm, starts a tracker and
//! seeder, and supervises a child `swarm-cli soak-worker` process that drives
//! the real engine, store, and core actor. The supervisor injects process
//! kills (the platform equivalent of `kill -9`) and swarm flaps; the worker
//! injects disk-full write faults, clock jumps, pause/resume churn, and
//! remove/re-add churn. At the end the supervisor independently verifies every
//! downloaded file by SHA-256 and requires every injected fault class to have
//! fired.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as ProcessCommand, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use swarm_core::{
    AddTorrentRequest, Clock, Core, CoreOptions, LocalTime, MobileConditions, SystemClock,
    TorrentSnapshot, Weekday,
};
use swarm_domain::{InfoHash, TorrentState};
use swarm_engine::testing::{
    KIB, TestSeeder, TestServer, TestingError, WriteFault, create_torrent_bytes, sha256_file,
    write_pattern_file,
};
use swarm_engine::{
    EngineConfig, LibrqbitEngine, ListenMode, RateLimits, TorrentEngine, TorrentSource,
};
use swarm_store::{SqliteStore, Store};

use crate::{CliError, TempWorkspace, resolve_absolute, safe_text, testing_error_kind, write_line};

/// Default full soak duration (72 hours).
pub(crate) const DEFAULT_SOAK_DURATION_SECS: u64 = 72 * 60 * 60;
/// Default torrent count for a full soak run.
pub(crate) const DEFAULT_SOAK_TORRENTS: usize = 120;
/// Shortest accepted soak duration.
pub(crate) const MIN_SOAK_DURATION_SECS: u64 = 10;
/// Longest accepted soak duration (7 days).
pub(crate) const MAX_SOAK_DURATION_SECS: u64 = 7 * 24 * 60 * 60;
/// Most torrents one harness run may create.
pub(crate) const MAX_SOAK_TORRENTS: usize = 500;

const SOAK_PIECE_LENGTH: u32 = 8 * 1024;
const SOAK_DATA_LEN: u64 = 96 * KIB;
const SOAK_EXTRA_LEN: u64 = 32 * KIB;
const SOAK_DATA_FILE: &str = "data.bin";
const SOAK_EXTRA_FILE: &str = "nested/extra.bin";
const SOAK_TRACKER_KEY: &str = "soak";
const SOAK_MANIFEST_FILE: &str = "manifest.txt";
const SOAK_STATUS_FILE: &str = "status.txt";
const SOAK_STATUS_TMP_FILE: &str = "status.tmp";
const SOAK_DRAIN_FILE: &str = "drain";
const SOAK_STATE_DIR: &str = "state";
const SOAK_SEED_DIR: &str = "seed";
const SOAK_TORRENTS_DIR: &str = "torrents";
const SOAK_WORKER_START_TIMEOUT: Duration = Duration::from_secs(120);
const SOAK_SHUTDOWN_GRACE: Duration = Duration::from_secs(30);
const SOAK_SEED_BASE: u64 = 0x50A4_0000;
const MIN_SOAK_UPLOAD_BPS: u64 = 64 * KIB;
const MAX_SOAK_UPLOAD_BPS: u64 = 4 * 1024 * KIB;
const SOAK_STATUS_KEYS: usize = 18;
const MINUTES_PER_DAY: i64 = 24 * 60;
const MINUTES_PER_WEEK: i64 = 7 * MINUTES_PER_DAY;

/// Clock offsets (milliseconds) applied in rotation by the chaos worker.
/// Includes backward jumps, large forward jumps, and a reset to zero.
const CLOCK_JUMPS_MS: [i64; 7] = [
    37 * 60_000,
    -11 * 60 * 60_000,
    26 * 60 * 60_000,
    -45 * 60_000,
    -2 * 24 * 60 * 60_000,
    5 * 60_000,
    0,
];

/// Timing plan derived from the run duration and torrent count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SoakPlan {
    duration: Duration,
    torrents: usize,
    kill_every: Duration,
    flap_every: Duration,
    flap_down: Duration,
    disk_every: Duration,
    disk_hold: Duration,
    clock_every: Duration,
    pause_every: Duration,
    churn_every: Duration,
    tracker_refresh: Duration,
    drain_timeout: Duration,
    upload_bps: u32,
    worker_tick: Duration,
    coordinator_poll: Duration,
}

impl SoakPlan {
    fn new(duration: Duration, torrents: usize) -> Self {
        let kill_every = clamp_duration(
            duration / 8,
            Duration::from_secs(8),
            Duration::from_hours(2),
        );
        let flap_every = clamp_duration(
            duration / 10,
            Duration::from_secs(4),
            Duration::from_hours(2),
        );
        let flap_down = clamp_duration(
            flap_every / 4,
            Duration::from_millis(300),
            Duration::from_secs(20),
        );
        let disk_every = clamp_duration(
            duration / 12,
            Duration::from_secs(5),
            Duration::from_hours(3),
        );
        let disk_hold = clamp_duration(
            disk_every / 5,
            Duration::from_millis(600),
            Duration::from_secs(10),
        );
        let clock_every = clamp_duration(
            duration / 20,
            Duration::from_secs(2),
            Duration::from_hours(1),
        );
        let pause_every = clamp_duration(
            duration / 30,
            Duration::from_secs(1),
            Duration::from_mins(15),
        );
        let churn_every = clamp_duration(
            duration / 12,
            Duration::from_secs(2),
            Duration::from_mins(30),
        );
        let tracker_refresh = clamp_duration(
            duration / 20,
            Duration::from_secs(1),
            Duration::from_secs(30),
        );
        let drain_timeout = clamp_duration(
            duration / 2,
            Duration::from_secs(15),
            Duration::from_mins(30),
        );
        let worker_tick = clamp_duration(
            duration / 200,
            Duration::from_millis(100),
            Duration::from_secs(1),
        );
        let coordinator_poll = clamp_duration(
            duration / 800,
            Duration::from_millis(20),
            Duration::from_millis(100),
        );
        let upload_bps = soak_upload_bps(duration, torrents);
        Self {
            duration,
            torrents,
            kill_every,
            flap_every,
            flap_down,
            disk_every,
            disk_hold,
            clock_every,
            pause_every,
            churn_every,
            tracker_refresh,
            drain_timeout,
            upload_bps,
            worker_tick,
            coordinator_poll,
        }
    }

    fn expected_kills(&self) -> u64 {
        expected_ticks(self.kill_every, self.duration)
    }

    fn expected_flaps(&self) -> u64 {
        expected_ticks(self.flap_every, self.duration)
    }

    fn describe(&self) -> String {
        format!(
            "duration_ms={} torrents={} kill_every_ms={} flap_every_ms={} flap_down_ms={} disk_every_ms={} disk_hold_ms={} clock_every_ms={} pause_every_ms={} churn_every_ms={} tracker_refresh_ms={} drain_timeout_ms={} upload_bps={}",
            self.duration.as_millis(),
            self.torrents,
            self.kill_every.as_millis(),
            self.flap_every.as_millis(),
            self.flap_down.as_millis(),
            self.disk_every.as_millis(),
            self.disk_hold.as_millis(),
            self.clock_every.as_millis(),
            self.pause_every.as_millis(),
            self.churn_every.as_millis(),
            self.tracker_refresh.as_millis(),
            self.drain_timeout.as_millis(),
            self.upload_bps,
        )
    }
}

fn clamp_duration(value: Duration, min: Duration, max: Duration) -> Duration {
    value.clamp(min, max)
}

fn expected_ticks(interval: Duration, duration: Duration) -> u64 {
    let interval_ms = interval.as_millis();
    let duration_ms = duration.as_millis();
    if interval_ms == 0 || duration_ms == 0 {
        return 0;
    }
    u64::try_from((duration_ms - 1) / interval_ms).unwrap_or(u64::MAX)
}

fn soak_upload_bps(duration: Duration, torrents: usize) -> u32 {
    let torrent_count = u64::try_from(torrents).unwrap_or(u64::MAX);
    let total_bytes = (SOAK_DATA_LEN + SOAK_EXTRA_LEN).saturating_mul(torrent_count);
    let seconds = duration.as_secs().max(1);
    let raw = total_bytes.saturating_mul(3) / seconds;
    let clamped = raw.clamp(MIN_SOAK_UPLOAD_BPS, MAX_SOAK_UPLOAD_BPS);
    u32::try_from(clamped).unwrap_or(u32::MAX)
}

/// Clock wrapper whose wall-clock offset can be changed at runtime.
struct ChaosClock {
    offset_ms: AtomicI64,
    base: SystemClock,
}

impl ChaosClock {
    fn new() -> Self {
        Self {
            offset_ms: AtomicI64::new(0),
            base: SystemClock::new(),
        }
    }

    fn set_offset_ms(&self, offset_ms: i64) {
        self.offset_ms.store(offset_ms, Ordering::SeqCst);
    }
}

impl Clock for ChaosClock {
    fn now_ms(&self) -> u64 {
        shift_epoch_ms(self.base.now_ms(), self.offset_ms.load(Ordering::SeqCst))
    }

    fn local_time(&self) -> LocalTime {
        shift_local_time(
            self.base.local_time(),
            self.offset_ms.load(Ordering::SeqCst),
        )
    }
}

fn shift_epoch_ms(base_ms: u64, offset_ms: i64) -> u64 {
    let shifted = i128::from(base_ms) + i128::from(offset_ms);
    if shifted <= 0 {
        return 0;
    }
    u64::try_from(shifted).unwrap_or(u64::MAX)
}

fn shift_local_time(base: LocalTime, offset_ms: i64) -> LocalTime {
    if offset_ms == 0 {
        return base;
    }
    let shift_minutes = offset_ms.div_euclid(60_000);
    let base_day = i64::try_from(base.weekday().index()).unwrap_or(0);
    let base_minute = i64::from(base.minute_of_day());
    let total =
        (base_day * MINUTES_PER_DAY + base_minute + shift_minutes).rem_euclid(MINUTES_PER_WEEK);
    let day = usize::try_from(total / MINUTES_PER_DAY).unwrap_or(0);
    let minute_of_day = total % MINUTES_PER_DAY;
    let hour = u8::try_from(minute_of_day / 60).unwrap_or(0);
    let minute = u8::try_from(minute_of_day % 60).unwrap_or(0);
    let weekday = Weekday::all().get(day).copied().unwrap_or(Weekday::Monday);
    LocalTime::new(weekday, hour, minute).unwrap_or(base)
}

/// One generated torrent entry in `<workspace>/manifest.txt`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ManifestTorrent {
    name: String,
    info_hash: InfoHash,
    torrent_relative: String,
}

/// Line-based harness manifest shared by the supervisor and worker.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Manifest {
    tracker_url: String,
    tracker_route: String,
    duration_ms: u64,
    tracker_refresh_ms: u64,
    piece_length: u32,
    torrents: Vec<ManifestTorrent>,
}

impl Manifest {
    fn render(&self) -> String {
        let mut out = String::from("version=1\n");
        let _ = writeln!(out, "tracker={}", self.tracker_url);
        let _ = writeln!(out, "route={}", self.tracker_route);
        let _ = writeln!(out, "duration_ms={}", self.duration_ms);
        let _ = writeln!(out, "tracker_refresh_ms={}", self.tracker_refresh_ms);
        let _ = writeln!(out, "piece_length={}", self.piece_length);
        for torrent in &self.torrents {
            let _ = writeln!(
                out,
                "torrent {} {} {}",
                torrent.name,
                torrent.info_hash.to_hex(),
                torrent.torrent_relative
            );
        }
        out
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines().filter(|line| !line.trim().is_empty());
        if lines.next()?.trim() != "version=1" {
            return None;
        }
        let mut tracker_url: Option<String> = None;
        let mut tracker_route: Option<String> = None;
        let mut duration_ms: Option<u64> = None;
        let mut tracker_refresh_ms: Option<u64> = None;
        let mut piece_length: Option<u32> = None;
        let mut torrents = Vec::new();
        let mut names = BTreeSet::new();
        let mut hashes = BTreeSet::new();
        for line in lines {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("torrent ") {
                if torrents.len() >= MAX_SOAK_TORRENTS {
                    return None;
                }
                let mut parts = rest.split_whitespace();
                let name = parts.next()?;
                let hash = parts.next()?;
                let relative = parts.next()?;
                if parts.next().is_some()
                    || !valid_torrent_name(name)
                    || !valid_torrent_relative(relative)
                {
                    return None;
                }
                let info_hash = hash.parse::<InfoHash>().ok()?;
                if !names.insert(name.to_owned()) || !hashes.insert(info_hash) {
                    return None;
                }
                torrents.push(ManifestTorrent {
                    name: name.to_owned(),
                    info_hash,
                    torrent_relative: relative.to_owned(),
                });
                continue;
            }
            let (key, value) = line.split_once('=')?;
            match key {
                "tracker" => {
                    if tracker_url.is_some() || !valid_tracker_url(value) {
                        return None;
                    }
                    tracker_url = Some(value.to_owned());
                }
                "route" => {
                    if tracker_route.is_some() || !valid_tracker_route(value) {
                        return None;
                    }
                    tracker_route = Some(value.to_owned());
                }
                "duration_ms" => {
                    if duration_ms.is_some() {
                        return None;
                    }
                    let parsed = value.parse::<u64>().ok()?;
                    if parsed == 0 {
                        return None;
                    }
                    duration_ms = Some(parsed);
                }
                "tracker_refresh_ms" => {
                    if tracker_refresh_ms.is_some() {
                        return None;
                    }
                    let parsed = value.parse::<u64>().ok()?;
                    if parsed == 0 || parsed > 600_000 {
                        return None;
                    }
                    tracker_refresh_ms = Some(parsed);
                }
                "piece_length" => {
                    if piece_length.is_some() {
                        return None;
                    }
                    let parsed = value.parse::<u32>().ok()?;
                    if parsed == 0 {
                        return None;
                    }
                    piece_length = Some(parsed);
                }
                _ => return None,
            }
        }
        if torrents.is_empty() {
            return None;
        }
        Some(Self {
            tracker_url: tracker_url?,
            tracker_route: tracker_route?,
            duration_ms: duration_ms?,
            tracker_refresh_ms: tracker_refresh_ms?,
            piece_length: piece_length?,
            torrents,
        })
    }
}

fn valid_torrent_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn valid_torrent_relative(relative: &str) -> bool {
    !relative.is_empty()
        && relative.len() <= 256
        && !relative.starts_with('/')
        && relative
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/'))
        && relative
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn valid_tracker_url(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://"))
        && url.len() <= 2_048
        && !url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
}

fn valid_tracker_route(route: &str) -> bool {
    route.starts_with('/')
        && route.len() <= 512
        && !route
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
}

/// Cumulative worker-side fault and churn counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SoakCounters {
    disk_faults: u64,
    disk_failures: u64,
    disk_recoveries: u64,
    clock_jumps: u64,
    pauses: u64,
    resumes: u64,
    churn_cycles: u64,
}

impl SoakCounters {
    fn add(&mut self, other: Self) {
        self.disk_faults = self.disk_faults.saturating_add(other.disk_faults);
        self.disk_failures = self.disk_failures.saturating_add(other.disk_failures);
        self.disk_recoveries = self.disk_recoveries.saturating_add(other.disk_recoveries);
        self.clock_jumps = self.clock_jumps.saturating_add(other.clock_jumps);
        self.pauses = self.pauses.saturating_add(other.pauses);
        self.resumes = self.resumes.saturating_add(other.resumes);
        self.churn_cycles = self.churn_cycles.saturating_add(other.churn_cycles);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoakPhase {
    Run,
    Drain,
    Done,
    DrainTimeout,
}

impl SoakPhase {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Drain => "drain",
            Self::Done => "done",
            Self::DrainTimeout => "drain_timeout",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "run" => Some(Self::Run),
            "drain" => Some(Self::Drain),
            "done" => Some(Self::Done),
            "drain_timeout" => Some(Self::DrainTimeout),
            _ => None,
        }
    }
}

/// Status snapshot written atomically by the worker and read by the supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SoakStatus {
    phase: SoakPhase,
    ticks: u64,
    managed: usize,
    complete: usize,
    seeding: usize,
    downloading: usize,
    checking: usize,
    queued: usize,
    paused: usize,
    failed: usize,
    counters: SoakCounters,
    clock_offset_ms: i64,
}

impl SoakStatus {
    fn from_snapshots(
        phase: SoakPhase,
        ticks: u64,
        snapshots: &[TorrentSnapshot],
        counters: SoakCounters,
        clock_offset_ms: i64,
    ) -> Self {
        let mut status = Self {
            phase,
            ticks,
            managed: snapshots.len(),
            complete: 0,
            seeding: 0,
            downloading: 0,
            checking: 0,
            queued: 0,
            paused: 0,
            failed: 0,
            counters,
            clock_offset_ms,
        };
        for snapshot in snapshots {
            if is_complete(snapshot) {
                status.complete += 1;
            }
            match snapshot.state {
                TorrentState::Seeding => status.seeding += 1,
                TorrentState::Downloading => status.downloading += 1,
                TorrentState::Checking => status.checking += 1,
                TorrentState::Queued => status.queued += 1,
                TorrentState::Paused => status.paused += 1,
                TorrentState::Failed => status.failed += 1,
                _ => {}
            }
        }
        status
    }

    fn render(&self) -> String {
        format!(
            "phase={}\nticks={}\nmanaged={}\ncomplete={}\nseeding={}\ndownloading={}\nchecking={}\nqueued={}\npaused={}\nfailed={}\ndisk_faults={}\ndisk_failures={}\ndisk_recoveries={}\nclock_jumps={}\npauses={}\nresumes={}\nchurn_cycles={}\nclock_offset_ms={}\n",
            self.phase.as_str(),
            self.ticks,
            self.managed,
            self.complete,
            self.seeding,
            self.downloading,
            self.checking,
            self.queued,
            self.paused,
            self.failed,
            self.counters.disk_faults,
            self.counters.disk_failures,
            self.counters.disk_recoveries,
            self.counters.clock_jumps,
            self.counters.pauses,
            self.counters.resumes,
            self.counters.churn_cycles,
            self.clock_offset_ms,
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = line.split_once('=')?;
            if map.insert(key, value).is_some() {
                return None;
            }
        }
        let num = |key: &str| -> Option<u64> { map.get(key)?.parse::<u64>().ok() };
        let status = Self {
            phase: SoakPhase::parse(map.get("phase").copied()?)?,
            ticks: num("ticks")?,
            managed: usize::try_from(num("managed")?).ok()?,
            complete: usize::try_from(num("complete")?).ok()?,
            seeding: usize::try_from(num("seeding")?).ok()?,
            downloading: usize::try_from(num("downloading")?).ok()?,
            checking: usize::try_from(num("checking")?).ok()?,
            queued: usize::try_from(num("queued")?).ok()?,
            paused: usize::try_from(num("paused")?).ok()?,
            failed: usize::try_from(num("failed")?).ok()?,
            counters: SoakCounters {
                disk_faults: num("disk_faults")?,
                disk_failures: num("disk_failures")?,
                disk_recoveries: num("disk_recoveries")?,
                clock_jumps: num("clock_jumps")?,
                pauses: num("pauses")?,
                resumes: num("resumes")?,
                churn_cycles: num("churn_cycles")?,
            },
            clock_offset_ms: map.get("clock_offset_ms").copied()?.parse::<i64>().ok()?,
        };
        if map.len() != SOAK_STATUS_KEYS {
            return None;
        }
        Some(status)
    }
}

fn is_complete(snapshot: &TorrentSnapshot) -> bool {
    snapshot.stats.finished && snapshot.stats.progress_bytes == snapshot.stats.total_bytes
}

fn read_status(workspace: &Path) -> Option<SoakStatus> {
    let text = fs::read_to_string(workspace.join(SOAK_STATUS_FILE)).ok()?;
    SoakStatus::parse(&text)
}

fn clear_status(workspace: &Path) {
    let _ = fs::remove_file(workspace.join(SOAK_STATUS_FILE));
}

fn write_status(workspace: &Path, status: &SoakStatus) -> Result<(), CliError> {
    let temporary = workspace.join(SOAK_STATUS_TMP_FILE);
    let destination = workspace.join(SOAK_STATUS_FILE);
    fs::write(&temporary, status.render()).map_err(|source| CliError::Io {
        operation: "write soak status",
        source,
    })?;
    if destination.exists() {
        fs::remove_file(&destination).map_err(|source| CliError::Io {
            operation: "replace soak status",
            source,
        })?;
    }
    fs::rename(&temporary, &destination).map_err(|source| CliError::Io {
        operation: "replace soak status",
        source,
    })
}

fn worker_log(args: fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stdout().lock(), "{args}");
}

fn soak_testing_error(stage: &'static str, error: &TestingError) -> CliError {
    CliError::Soak {
        stage,
        kind: testing_error_kind(error),
    }
}

struct SoakWorkspace {
    path: PathBuf,
    temporary: Option<TempWorkspace>,
}

impl SoakWorkspace {
    fn create(explicit: Option<PathBuf>) -> Result<Self, CliError> {
        if let Some(raw) = explicit {
            let path = resolve_absolute(raw, "workspace")?;
            if path.exists() {
                let mut entries = fs::read_dir(&path).map_err(|source| CliError::Io {
                    operation: "read soak workspace",
                    source,
                })?;
                if entries.next().is_some() {
                    return Err(CliError::InvalidInput {
                        field: "workspace",
                        rule: "not_empty",
                    });
                }
            } else {
                fs::create_dir_all(&path).map_err(|source| CliError::Io {
                    operation: "create soak workspace",
                    source,
                })?;
            }
            return Ok(Self {
                path,
                temporary: None,
            });
        }
        let temporary = TempWorkspace::create()?;
        let path = temporary.path().to_path_buf();
        Ok(Self {
            path,
            temporary: Some(temporary),
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn state_root(&self) -> PathBuf {
        self.path.join(SOAK_STATE_DIR)
    }

    fn downloads_root(&self) -> PathBuf {
        self.state_root().join("downloads")
    }

    fn seed_root(&self) -> PathBuf {
        self.path.join(SOAK_SEED_DIR)
    }

    fn torrents_root(&self) -> PathBuf {
        self.path.join(SOAK_TORRENTS_DIR)
    }

    fn manifest_path(&self) -> PathBuf {
        self.path.join(SOAK_MANIFEST_FILE)
    }

    fn drain_path(&self) -> PathBuf {
        self.path.join(SOAK_DRAIN_FILE)
    }
}

struct SoakTorrent {
    name: String,
    torrent_bytes: Vec<u8>,
    seed_dir: PathBuf,
}

// ---------------------------------------------------------------------------
// Supervisor (`swarm-cli soak`)
// ---------------------------------------------------------------------------

/// Runs the soak supervisor with the requested duration, torrent count, and
/// optional persistent (non-deleted) workspace.
pub(crate) async fn run_soak(
    duration_secs: u64,
    torrents: usize,
    workspace: Option<PathBuf>,
) -> Result<(), CliError> {
    let plan = SoakPlan::new(Duration::from_secs(duration_secs), torrents);
    let workspace = SoakWorkspace::create(workspace)?;
    write_line(format_args!("soak: plan {}", plan.describe()))?;
    if workspace.temporary.is_none() {
        write_line(format_args!(
            "soak: workspace {}",
            workspace.path().display()
        ))?;
    }
    let mut server = TestServer::start()
        .await
        .map_err(|error| soak_testing_error("start_tracker", &error))?;
    let outcome = soak_with_server(&workspace, &mut server, &plan).await;
    server.stop().await;
    outcome
}

async fn soak_with_server(
    workspace: &SoakWorkspace,
    server: &mut TestServer,
    plan: &SoakPlan,
) -> Result<(), CliError> {
    let tracker_url = server.tracker_url(SOAK_TRACKER_KEY);
    let tracker_route = TestServer::tracker_route(SOAK_TRACKER_KEY);
    let torrents = generate_soak(workspace, plan, &tracker_url, &tracker_route).await?;
    let mut seeder = Some(start_soaker(&torrents, plan.upload_bps, "start_seeder").await?);
    configure_tracker(server, &tracker_route, seeder.as_ref())?;
    let outcome = supervise_soak(
        workspace,
        server,
        &tracker_route,
        &torrents,
        &mut seeder,
        plan,
    )
    .await;
    if let Some(mut active) = seeder.take() {
        active.stop().await;
    }
    outcome
}

fn configure_tracker(
    server: &TestServer,
    tracker_route: &str,
    seeder: Option<&TestSeeder>,
) -> Result<(), CliError> {
    let peers = match seeder {
        Some(active) => vec![active.listen_addr()],
        None => Vec::new(),
    };
    server
        .set_peers(tracker_route, peers)
        .map_err(|error| soak_testing_error("configure_tracker", &error))
}

async fn start_soaker(
    torrents: &[SoakTorrent],
    upload_bps: u32,
    stage: &'static str,
) -> Result<TestSeeder, CliError> {
    let entries: Vec<(Vec<u8>, PathBuf)> = torrents
        .iter()
        .map(|torrent| (torrent.torrent_bytes.clone(), torrent.seed_dir.clone()))
        .collect();
    TestSeeder::start_many(entries, Some(upload_bps))
        .await
        .map_err(|error| soak_testing_error(stage, &error))
}

async fn generate_soak(
    workspace: &SoakWorkspace,
    plan: &SoakPlan,
    tracker_url: &str,
    tracker_route: &str,
) -> Result<Vec<SoakTorrent>, CliError> {
    let seed_root = workspace.seed_root();
    let torrents_root = workspace.torrents_root();
    for directory in [seed_root.as_path(), torrents_root.as_path()] {
        fs::create_dir_all(directory).map_err(|source| CliError::Io {
            operation: "create soak workspace directory",
            source,
        })?;
    }
    let mut torrents = Vec::with_capacity(plan.torrents);
    let mut manifest_entries = Vec::with_capacity(plan.torrents);
    for index in 0..plan.torrents {
        let name = format!("soak-{index:04}");
        let seed_dir = seed_root.join(&name);
        let seed_index = u64::try_from(index).unwrap_or(0);
        let base_seed = SOAK_SEED_BASE + seed_index.saturating_mul(2);
        write_pattern_file(&seed_dir.join(SOAK_DATA_FILE), SOAK_DATA_LEN, base_seed)
            .map_err(|error| soak_testing_error("write_seed_file", &error))?;
        write_pattern_file(
            &seed_dir.join(SOAK_EXTRA_FILE),
            SOAK_EXTRA_LEN,
            base_seed + 1,
        )
        .map_err(|error| soak_testing_error("write_seed_file", &error))?;
        let created = create_torrent_bytes(
            &seed_dir,
            Some(&name),
            vec![tracker_url.to_owned()],
            SOAK_PIECE_LENGTH,
        )
        .await
        .map_err(|error| soak_testing_error("create_torrent", &error))?;
        let hash_hex = created.info_hash.to_hex();
        let torrent_relative = format!("{SOAK_TORRENTS_DIR}/{hash_hex}.torrent");
        fs::write(workspace.path().join(&torrent_relative), &created.bytes).map_err(|source| {
            CliError::Io {
                operation: "write soak torrent",
                source,
            }
        })?;
        manifest_entries.push(ManifestTorrent {
            name: name.clone(),
            info_hash: created.info_hash,
            torrent_relative: torrent_relative.clone(),
        });
        torrents.push(SoakTorrent {
            name,
            torrent_bytes: created.bytes.to_vec(),
            seed_dir,
        });
    }
    let manifest = Manifest {
        tracker_url: tracker_url.to_owned(),
        tracker_route: tracker_route.to_owned(),
        duration_ms: u64::try_from(plan.duration.as_millis()).unwrap_or(u64::MAX),
        tracker_refresh_ms: u64::try_from(plan.tracker_refresh.as_millis()).unwrap_or(u64::MAX),
        piece_length: SOAK_PIECE_LENGTH,
        torrents: manifest_entries,
    };
    fs::write(workspace.manifest_path(), manifest.render()).map_err(|source| CliError::Io {
        operation: "write soak manifest",
        source,
    })?;
    Ok(torrents)
}

struct WorkerProcess {
    child: Child,
}

impl WorkerProcess {
    fn spawn(workspace: &Path) -> Result<Self, CliError> {
        let executable = std::env::current_exe().map_err(|source| CliError::Io {
            operation: "locate soak worker binary",
            source,
        })?;
        let child = ProcessCommand::new(executable)
            .arg("soak-worker")
            .arg("--workspace")
            .arg(workspace)
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|source| CliError::Io {
                operation: "spawn soak worker",
                source,
            })?;
        Ok(Self { child })
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>, CliError> {
        self.child.try_wait().map_err(|source| CliError::Io {
            operation: "poll soak worker",
            source,
        })
    }

    fn kill_and_wait(&mut self) -> Result<(), CliError> {
        if self.try_wait()?.is_some() {
            return Err(CliError::Soak {
                stage: "run",
                kind: "worker_exit",
            });
        }
        self.child.kill().map_err(|source| CliError::Io {
            operation: "kill soak worker",
            source,
        })?;
        self.child.wait().map_err(|source| CliError::Io {
            operation: "reap soak worker",
            source,
        })?;
        Ok(())
    }
}

impl Drop for WorkerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn supervise_soak(
    workspace: &SoakWorkspace,
    server: &TestServer,
    tracker_route: &str,
    torrents: &[SoakTorrent],
    seeder: &mut Option<TestSeeder>,
    plan: &SoakPlan,
) -> Result<(), CliError> {
    let mut worker = WorkerProcess::spawn(workspace.path())?;
    wait_for_worker_start(workspace, &mut worker, plan).await?;

    let run_start = Instant::now();
    let run_end = run_start + plan.duration;
    let mut next_kill = run_start + plan.kill_every;
    let mut next_flap = run_start + plan.flap_every;
    let mut flap_restore: Option<Instant> = None;
    let mut totals = SoakCounters::default();
    let mut last_status = read_status(workspace.path());
    let mut kills = 0_u64;
    let mut flaps = 0_u64;

    loop {
        if let Some(status) = read_status(workspace.path()) {
            last_status = Some(status);
        }
        let now = Instant::now();
        if now >= run_end {
            break;
        }
        if flap_restore.is_some_and(|until| now >= until) {
            restore_seeder(server, tracker_route, torrents, seeder, plan).await?;
            flap_restore = None;
            write_line(format_args!("soak: flap restored"))?;
        }
        let now = Instant::now();
        if now >= run_end {
            break;
        }
        if flap_restore.is_none() && now >= next_flap && next_flap < run_end {
            if let Some(mut active) = seeder.take() {
                active.stop().await;
            }
            configure_tracker(server, tracker_route, None)?;
            flap_restore = Some(Instant::now() + plan.flap_down);
            flaps += 1;
            write_line(format_args!("soak: flap seq={flaps} down"))?;
            next_flap += plan.flap_every;
        }
        let now = Instant::now();
        if now >= run_end {
            break;
        }
        if now >= next_kill {
            if let Some(status) = last_status.take() {
                totals.add(status.counters);
            }
            worker.kill_and_wait()?;
            clear_status(workspace.path());
            kills += 1;
            write_line(format_args!("soak: kill seq={kills}"))?;
            worker = WorkerProcess::spawn(workspace.path())?;
            write_line(format_args!("soak: restart seq={kills}"))?;
            next_kill += plan.kill_every;
        }
        if worker.try_wait()?.is_some() {
            return Err(CliError::Soak {
                stage: "run",
                kind: "worker_exit",
            });
        }
        tokio::time::sleep(plan.coordinator_poll).await;
    }

    if flap_restore.is_some() {
        restore_seeder(server, tracker_route, torrents, seeder, plan).await?;
        write_line(format_args!("soak: flap restored"))?;
    }
    fs::write(workspace.drain_path(), b"drain\n").map_err(|source| CliError::Io {
        operation: "write soak drain signal",
        source,
    })?;
    write_line(format_args!("soak: drain requested"))?;

    let drain_deadline = Instant::now() + plan.drain_timeout + SOAK_SHUTDOWN_GRACE;
    let status = wait_for_worker_drain(workspace, &mut worker, plan, drain_deadline).await?;
    totals.add(status.counters);
    verify_and_report(workspace, torrents, plan, kills, flaps, totals).await
}

async fn wait_for_worker_start(
    workspace: &SoakWorkspace,
    worker: &mut WorkerProcess,
    plan: &SoakPlan,
) -> Result<(), CliError> {
    let deadline = Instant::now() + SOAK_WORKER_START_TIMEOUT;
    loop {
        if worker.try_wait()?.is_some() {
            return Err(CliError::Soak {
                stage: "worker_start",
                kind: "worker_exit",
            });
        }
        let ready = read_status(workspace.path()).is_some_and(|status| {
            status.phase == SoakPhase::Run && status.managed == plan.torrents
        });
        if ready {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(CliError::Soak {
                stage: "worker_start",
                kind: "timeout",
            });
        }
        tokio::time::sleep(plan.coordinator_poll).await;
    }
}

async fn wait_for_worker_drain(
    workspace: &SoakWorkspace,
    worker: &mut WorkerProcess,
    plan: &SoakPlan,
    deadline: Instant,
) -> Result<SoakStatus, CliError> {
    loop {
        if let Some(exit) = worker.try_wait()? {
            let status = read_status(workspace.path());
            return match status {
                Some(status) if status.phase == SoakPhase::Done && exit.success() => {
                    if status.managed != plan.torrents || status.complete != plan.torrents {
                        return Err(CliError::Soak {
                            stage: "drain",
                            kind: "incomplete",
                        });
                    }
                    Ok(status)
                }
                Some(status) if status.phase == SoakPhase::DrainTimeout => Err(CliError::Soak {
                    stage: "drain",
                    kind: "drain_timeout",
                }),
                _ => Err(CliError::Soak {
                    stage: "drain",
                    kind: "worker_exit",
                }),
            };
        }
        if Instant::now() >= deadline {
            return Err(CliError::Soak {
                stage: "drain",
                kind: "timeout",
            });
        }
        tokio::time::sleep(plan.coordinator_poll).await;
    }
}

async fn restore_seeder(
    server: &TestServer,
    tracker_route: &str,
    torrents: &[SoakTorrent],
    seeder: &mut Option<TestSeeder>,
    plan: &SoakPlan,
) -> Result<(), CliError> {
    let restored = start_soaker(torrents, plan.upload_bps, "restore_seeder").await?;
    configure_tracker(server, tracker_route, Some(&restored))?;
    *seeder = Some(restored);
    Ok(())
}

async fn verify_and_report(
    workspace: &SoakWorkspace,
    torrents: &[SoakTorrent],
    plan: &SoakPlan,
    kills: u64,
    flaps: u64,
    totals: SoakCounters,
) -> Result<(), CliError> {
    let files = verify_downloads(workspace, torrents).await?;
    write_line(format_args!(
        "soak: verified torrents={} files={} mismatches=0",
        torrents.len(),
        files
    ))?;
    let expected_kills = plan.expected_kills();
    if kills == 0 || kills < expected_kills {
        return Err(CliError::Soak {
            stage: "criteria",
            kind: "kills",
        });
    }
    let expected_flaps = plan.expected_flaps();
    if flaps == 0 || flaps < expected_flaps {
        return Err(CliError::Soak {
            stage: "criteria",
            kind: "flaps",
        });
    }
    let checks = [
        ("disk_faults", totals.disk_faults),
        ("disk_failures", totals.disk_failures),
        ("disk_recoveries", totals.disk_recoveries),
        ("clock_jumps", totals.clock_jumps),
        ("pauses", totals.pauses),
        ("resumes", totals.resumes),
        ("churn_cycles", totals.churn_cycles),
    ];
    for (kind, value) in checks {
        if value == 0 {
            return Err(CliError::Soak {
                stage: "criteria",
                kind,
            });
        }
    }
    write_line(format_args!(
        "soak: stats kills={kills} restarts={kills} flaps={flaps} disk_faults={} disk_failures={} disk_recoveries={} clock_jumps={} pauses={} resumes={} churn_cycles={}",
        totals.disk_faults,
        totals.disk_failures,
        totals.disk_recoveries,
        totals.clock_jumps,
        totals.pauses,
        totals.resumes,
        totals.churn_cycles,
    ))?;
    write_line(format_args!("soak: PASS"))
}

async fn verify_downloads(
    workspace: &SoakWorkspace,
    torrents: &[SoakTorrent],
) -> Result<usize, CliError> {
    let downloads = workspace.downloads_root();
    let mut verified = 0_usize;
    for torrent in torrents {
        for relative in [SOAK_DATA_FILE, SOAK_EXTRA_FILE] {
            let expected_path = torrent.seed_dir.join(relative);
            let actual_path = downloads.join(&torrent.name).join(relative);
            let expected_hash = sha256_file(&expected_path)
                .await
                .map_err(|error| soak_testing_error("verify", &error))?;
            let actual_hash = sha256_file(&actual_path)
                .await
                .map_err(|error| soak_testing_error("verify", &error))?;
            if expected_hash != actual_hash {
                return Err(CliError::Soak {
                    stage: "verify",
                    kind: "hash_mismatch",
                });
            }
            verified += 1;
        }
    }
    Ok(verified)
}

// ---------------------------------------------------------------------------
// Worker (`swarm-cli soak-worker`)
// ---------------------------------------------------------------------------

/// Runs one worker process lifetime: open state, reconcile torrents, inject
/// worker-side faults until the drain signal appears, then drain and exit.
pub(crate) async fn run_soak_worker(workspace: PathBuf) -> Result<(), CliError> {
    let workspace = resolve_absolute(workspace, "workspace")?;
    let manifest_text =
        fs::read_to_string(workspace.join(SOAK_MANIFEST_FILE)).map_err(|source| CliError::Io {
            operation: "read soak manifest",
            source,
        })?;
    let manifest = Manifest::parse(&manifest_text).ok_or(CliError::InvalidInput {
        field: "manifest",
        rule: "invalid",
    })?;
    let state_dir = workspace.join(SOAK_STATE_DIR);
    let fault = WriteFault::new();
    let clock = Arc::new(ChaosClock::new());
    let core_clock: Arc<dyn Clock> = clock.clone();
    let core = open_soak_core(&state_dir, &manifest, fault.clone(), core_clock).await?;
    let outcome = soak_worker_work(&workspace, &state_dir, &manifest, &core, &fault, &clock).await;
    let shutdown = core.shutdown().await;
    outcome?;
    shutdown.map_err(CliError::Core)?;
    worker_log(format_args!(
        "soak-worker: exit torrents={}",
        manifest.torrents.len()
    ));
    Ok(())
}

async fn open_soak_core(
    state_dir: &Path,
    manifest: &Manifest,
    fault: WriteFault,
    clock: Arc<dyn Clock>,
) -> Result<Core, CliError> {
    let downloads = state_dir.join("downloads");
    let engine_dir = state_dir.join("engine");
    for directory in [state_dir, downloads.as_path(), engine_dir.as_path()] {
        fs::create_dir_all(directory).map_err(|source| CliError::Io {
            operation: "create soak state directory",
            source,
        })?;
    }
    let store = SqliteStore::open(&state_dir.join("swarm.sqlite3")).await?;
    let mut config = EngineConfig::new(&downloads);
    config.persistence_dir = Some(engine_dir);
    config.listen_addr = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    config.listen_mode = ListenMode::TcpOnly;
    config.enable_dht = false;
    config.enable_trackers = true;
    config.enable_local_discovery = false;
    config.enable_upnp = false;
    config.rate_limits = RateLimits::UNLIMITED;
    config.allow_private_test_network = true;
    config.force_tracker_interval = Some(Duration::from_millis(manifest.tracker_refresh_ms));
    let engine = LibrqbitEngine::start_with_write_fault(config, fault).await?;
    let engine: Arc<dyn TorrentEngine> = Arc::new(engine);
    let store: Arc<dyn Store> = Arc::new(store);
    let (core, _report) =
        match Core::start(engine.clone(), store, clock, CoreOptions::default()).await {
            Ok(started) => started,
            Err(error) => {
                drop(engine.shutdown().await);
                return Err(CliError::Core(error));
            }
        };
    if let Err(error) = core
        .set_transfer_conditions(MobileConditions::unrestricted())
        .await
    {
        drop(core.shutdown().await);
        drop(engine.shutdown().await);
        return Err(CliError::Core(error));
    }
    Ok(core)
}

struct WorkerContext<'a> {
    workspace: &'a Path,
    state_dir: &'a Path,
    manifest: &'a Manifest,
    core: &'a Core,
    fault: &'a WriteFault,
    clock: &'a ChaosClock,
    plan: &'a SoakPlan,
    counters: SoakCounters,
    clock_offset_ms: i64,
    clock_jump_index: usize,
    paused_by_chaos: BTreeSet<InfoHash>,
    failed_seen: BTreeSet<InfoHash>,
    disk_active_until: Option<Instant>,
    pause_cursor: usize,
    churn_cursor: usize,
    ticks: u64,
}

impl WorkerContext<'_> {
    fn persist_status(
        &self,
        phase: SoakPhase,
        snapshots: &[TorrentSnapshot],
    ) -> Result<(), CliError> {
        let status = SoakStatus::from_snapshots(
            phase,
            self.ticks,
            snapshots,
            self.counters,
            self.clock_offset_ms,
        );
        write_status(self.workspace, &status)
    }

    fn note_disk_failures(&mut self, snapshots: &[TorrentSnapshot]) {
        if !self.fault.is_active() {
            return;
        }
        for snapshot in snapshots {
            if snapshot.state == TorrentState::Failed && self.failed_seen.insert(snapshot.info_hash)
            {
                self.counters.disk_failures = self.counters.disk_failures.saturating_add(1);
            }
        }
    }

    async fn clear_disk_fault(&mut self) -> Result<(), CliError> {
        let fresh = self.core.sample().await?;
        self.note_disk_failures(&fresh);
        self.fault.set_active(false);
        let failed: Vec<InfoHash> = fresh
            .iter()
            .filter(|snapshot| snapshot.state == TorrentState::Failed)
            .map(|snapshot| snapshot.info_hash)
            .collect();
        let mut resumed = 0_u64;
        for hash in failed {
            self.core.resume(hash).await?;
            resumed = resumed.saturating_add(1);
        }
        if resumed > 0 {
            self.counters.disk_recoveries = self.counters.disk_recoveries.saturating_add(1);
        }
        self.disk_active_until = None;
        self.failed_seen.clear();
        worker_log(format_args!(
            "soak-worker: fault disk_full cleared resumed={resumed}"
        ));
        Ok(())
    }

    async fn inject_disk_fault(&mut self, snapshots: &[TorrentSnapshot]) -> Result<(), CliError> {
        let has_active = snapshots.iter().any(|snapshot| {
            matches!(
                snapshot.state,
                TorrentState::Downloading | TorrentState::Checking
            )
        });
        if !has_active {
            // Re-add a completed torrent so the injected fault has a live piece
            // writer instead of firing into an idle seeding set.
            self.churn_one(snapshots).await?;
        }
        self.failed_seen.clear();
        self.fault.set_active(true);
        self.disk_active_until = Some(Instant::now() + self.plan.disk_hold);
        self.counters.disk_faults = self.counters.disk_faults.saturating_add(1);
        worker_log(format_args!(
            "soak-worker: fault disk_full active hold_ms={}",
            self.plan.disk_hold.as_millis()
        ));
        Ok(())
    }

    fn clock_tick(&mut self) {
        let index = self.clock_jump_index % CLOCK_JUMPS_MS.len();
        let offset = CLOCK_JUMPS_MS.get(index).copied().unwrap_or(0);
        self.clock_jump_index = self.clock_jump_index.wrapping_add(1);
        self.clock_offset_ms = offset;
        self.clock.set_offset_ms(offset);
        self.counters.clock_jumps = self.counters.clock_jumps.saturating_add(1);
        worker_log(format_args!("soak-worker: clock_jump offset_ms={offset}"));
    }

    async fn pause_tick(&mut self, snapshots: &[TorrentSnapshot]) -> Result<(), CliError> {
        if let Some(hash) = self.paused_by_chaos.iter().next().copied() {
            self.paused_by_chaos.remove(&hash);
            self.core.resume(hash).await?;
            self.counters.resumes = self.counters.resumes.saturating_add(1);
            worker_log(format_args!("soak-worker: resume chaos=1"));
            return Ok(());
        }
        let total = snapshots.len();
        if total == 0 {
            return Ok(());
        }
        for offset in 0..total {
            let index = self.pause_cursor.wrapping_add(offset) % total;
            let Some(snapshot) = snapshots.get(index) else {
                continue;
            };
            if matches!(
                snapshot.state,
                TorrentState::Downloading | TorrentState::Seeding | TorrentState::Checking
            ) {
                self.core.pause(snapshot.info_hash).await?;
                self.paused_by_chaos.insert(snapshot.info_hash);
                self.pause_cursor = index.wrapping_add(1) % total;
                self.counters.pauses = self.counters.pauses.saturating_add(1);
                worker_log(format_args!(
                    "soak-worker: pause torrent={}",
                    safe_text(&snapshot.name)
                ));
                return Ok(());
            }
        }
        Ok(())
    }

    async fn churn_one(&mut self, snapshots: &[TorrentSnapshot]) -> Result<bool, CliError> {
        let total = snapshots.len();
        if total == 0 {
            return Ok(false);
        }
        for offset in 0..total {
            let index = self.churn_cursor.wrapping_add(offset) % total;
            let Some(snapshot) = snapshots.get(index) else {
                continue;
            };
            if !is_complete(snapshot) || self.paused_by_chaos.contains(&snapshot.info_hash) {
                continue;
            }
            let info_hash = snapshot.info_hash;
            let torrent = self
                .manifest
                .torrents
                .iter()
                .find(|candidate| candidate.info_hash == info_hash)
                .ok_or(CliError::Soak {
                    stage: "churn",
                    kind: "manifest",
                })?;
            self.core.remove(info_hash, true).await?;
            let bytes =
                fs::read(self.workspace.join(&torrent.torrent_relative)).map_err(|source| {
                    CliError::Io {
                        operation: "read soak torrent",
                        source,
                    }
                })?;
            let mut request = AddTorrentRequest::new(TorrentSource::TorrentFile(bytes));
            request.output_folder = Some(self.state_dir.join("downloads").join(&torrent.name));
            self.core.add(request).await?;
            self.churn_cursor = index.wrapping_add(1) % total;
            self.counters.churn_cycles = self.counters.churn_cycles.saturating_add(1);
            worker_log(format_args!("soak-worker: churn torrent={}", torrent.name));
            return Ok(true);
        }
        Ok(false)
    }

    async fn drain(&mut self) -> Result<(), CliError> {
        self.fault.set_active(false);
        self.disk_active_until = None;
        if self.clock_offset_ms != 0 {
            self.clock_offset_ms = 0;
            self.clock.set_offset_ms(0);
        }
        let deadline = Instant::now() + self.plan.drain_timeout;
        let mut logged_resume = false;
        loop {
            let snapshots = self.core.sample().await?;
            let mut resumed_paused = 0_u64;
            let mut resumed_failed = 0_u64;
            for snapshot in &snapshots {
                match snapshot.state {
                    TorrentState::Paused => {
                        self.core.resume(snapshot.info_hash).await?;
                        self.counters.resumes = self.counters.resumes.saturating_add(1);
                        resumed_paused = resumed_paused.saturating_add(1);
                    }
                    TorrentState::Failed => {
                        self.core.resume(snapshot.info_hash).await?;
                        self.counters.disk_recoveries =
                            self.counters.disk_recoveries.saturating_add(1);
                        resumed_failed = resumed_failed.saturating_add(1);
                    }
                    _ => {}
                }
            }
            self.paused_by_chaos.clear();
            if (resumed_paused > 0 || resumed_failed > 0) && !logged_resume {
                worker_log(format_args!(
                    "soak-worker: drain resumed paused={resumed_paused} failed={resumed_failed}"
                ));
                logged_resume = true;
            }
            self.ticks = self.ticks.saturating_add(1);
            self.persist_status(SoakPhase::Drain, &snapshots)?;
            let drained = snapshots.len() == self.manifest.torrents.len()
                && snapshots.iter().all(|snapshot| {
                    is_complete(snapshot)
                        && !matches!(snapshot.state, TorrentState::Paused | TorrentState::Failed)
                });
            if drained {
                self.persist_status(SoakPhase::Done, &snapshots)?;
                worker_log(format_args!(
                    "soak-worker: drain complete torrents={}",
                    snapshots.len()
                ));
                return Ok(());
            }
            if Instant::now() >= deadline {
                let complete = snapshots.iter().filter(|s| is_complete(s)).count();
                self.persist_status(SoakPhase::DrainTimeout, &snapshots)?;
                worker_log(format_args!(
                    "soak-worker: drain timeout complete={complete} torrents={}",
                    self.manifest.torrents.len()
                ));
                return Err(CliError::Soak {
                    stage: "drain",
                    kind: "drain_timeout",
                });
            }
            tokio::time::sleep(self.plan.worker_tick).await;
        }
    }
}

// Recovery after a kill: resume any torrent a previous worker left paused or
// failed, then re-add anything missing (for example a kill between remove and
// re-add during churn).
async fn reconcile_after_start(
    workspace: &Path,
    downloads: &Path,
    manifest: &Manifest,
    core: &Core,
    counters: &mut SoakCounters,
) -> Result<(), CliError> {
    let existing = core.list().await?;
    let mut managed = BTreeSet::new();
    for snapshot in existing {
        managed.insert(snapshot.info_hash);
        match snapshot.state {
            TorrentState::Paused => {
                core.resume(snapshot.info_hash).await?;
                counters.resumes = counters.resumes.saturating_add(1);
            }
            TorrentState::Failed => {
                core.resume(snapshot.info_hash).await?;
                counters.disk_recoveries = counters.disk_recoveries.saturating_add(1);
            }
            _ => {}
        }
    }
    for torrent in &manifest.torrents {
        if managed.contains(&torrent.info_hash) {
            continue;
        }
        let path = workspace.join(&torrent.torrent_relative);
        let bytes = fs::read(&path).map_err(|source| CliError::Io {
            operation: "read soak torrent",
            source,
        })?;
        if bytes.is_empty() {
            return Err(CliError::InvalidInput {
                field: "torrent",
                rule: "empty_file",
            });
        }
        let mut request = AddTorrentRequest::new(TorrentSource::TorrentFile(bytes));
        request.output_folder = Some(downloads.join(&torrent.name));
        core.add(request).await?;
    }
    Ok(())
}

async fn soak_worker_work(
    workspace: &Path,
    state_dir: &Path,
    manifest: &Manifest,
    core: &Core,
    fault: &WriteFault,
    clock: &ChaosClock,
) -> Result<(), CliError> {
    let plan = SoakPlan::new(
        Duration::from_millis(manifest.duration_ms),
        manifest.torrents.len(),
    );
    let downloads = state_dir.join("downloads");
    let mut context = WorkerContext {
        workspace,
        state_dir,
        manifest,
        core,
        fault,
        clock,
        plan: &plan,
        counters: SoakCounters::default(),
        clock_offset_ms: 0,
        clock_jump_index: 0,
        paused_by_chaos: BTreeSet::new(),
        failed_seen: BTreeSet::new(),
        disk_active_until: None,
        pause_cursor: 0,
        churn_cursor: 0,
        ticks: 0,
    };

    reconcile_after_start(workspace, &downloads, manifest, core, &mut context.counters).await?;

    let mut snapshots = core.sample().await?;
    context.persist_status(SoakPhase::Run, &snapshots)?;
    let start = Instant::now();
    let mut next_clock = start + plan.clock_every;
    let mut next_pause = start + plan.pause_every;
    let mut next_churn = start + plan.churn_every;
    let mut next_disk = start + plan.disk_every;

    loop {
        snapshots = core.sample().await?;
        context.note_disk_failures(&snapshots);
        if workspace.join(SOAK_DRAIN_FILE).exists() {
            context.drain().await?;
            return Ok(());
        }
        let now = Instant::now();
        if context.disk_active_until.is_some_and(|until| now >= until) {
            context.clear_disk_fault().await?;
        }
        while now >= next_clock {
            context.clock_tick();
            next_clock += plan.clock_every;
        }
        if now >= next_pause {
            context.pause_tick(&snapshots).await?;
            next_pause += plan.pause_every;
        }
        if now >= next_churn {
            context.churn_one(&snapshots).await?;
            next_churn += plan.churn_every;
        }
        if now >= next_disk && !context.fault.is_active() {
            context.inject_disk_fault(&snapshots).await?;
            next_disk += plan.disk_every;
        }
        context.ticks = context.ticks.saturating_add(1);
        context.persist_status(SoakPhase::Run, &snapshots)?;
        tokio::time::sleep(plan.worker_tick).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_scales_intervals_for_short_and_full_runs() {
        let short = SoakPlan::new(Duration::from_secs(15), 4);
        assert_eq!(short.kill_every, Duration::from_secs(8));
        assert_eq!(short.flap_every, Duration::from_secs(4));
        assert_eq!(short.flap_down, Duration::from_secs(1));
        assert_eq!(short.disk_every, Duration::from_secs(5));
        assert_eq!(short.disk_hold, Duration::from_secs(1));
        assert_eq!(short.clock_every, Duration::from_secs(2));
        assert_eq!(short.pause_every, Duration::from_secs(1));
        assert_eq!(short.churn_every, Duration::from_secs(2));
        assert_eq!(short.tracker_refresh, Duration::from_secs(1));
        assert_eq!(short.drain_timeout, Duration::from_secs(15));
        assert_eq!(short.upload_bps, 104_857);
        assert_eq!(short.expected_kills(), 1);
        assert_eq!(short.expected_flaps(), 3);

        let full = SoakPlan::new(Duration::from_hours(72), 120);
        assert_eq!(full.kill_every, Duration::from_hours(2));
        assert_eq!(full.flap_every, Duration::from_hours(2));
        assert_eq!(full.flap_down, Duration::from_secs(20));
        assert_eq!(full.disk_every, Duration::from_hours(3));
        assert_eq!(full.disk_hold, Duration::from_secs(10));
        assert_eq!(full.clock_every, Duration::from_hours(1));
        assert_eq!(full.pause_every, Duration::from_mins(15));
        assert_eq!(full.churn_every, Duration::from_mins(30));
        assert_eq!(full.tracker_refresh, Duration::from_secs(30));
        assert_eq!(full.drain_timeout, Duration::from_mins(30));
        assert_eq!(full.upload_bps, 65_536);
        assert_eq!(full.expected_kills(), 35);
        assert_eq!(full.expected_flaps(), 35);
    }

    #[test]
    fn shifted_clock_handles_forward_backward_and_epoch_floor() {
        assert_eq!(shift_epoch_ms(1_000, 250), 1_250);
        assert_eq!(shift_epoch_ms(100, -250), 0);
        let base = LocalTime::new(Weekday::Monday, 0, 10).expect("local time");
        let forward = shift_local_time(base, 30 * 60_000);
        assert_eq!(forward.weekday(), Weekday::Monday);
        assert_eq!(forward.hour(), 0);
        assert_eq!(forward.minute(), 40);
        let wrapped = shift_local_time(base, -20 * 60_000);
        assert_eq!(wrapped.weekday(), Weekday::Sunday);
        assert_eq!(wrapped.hour(), 23);
        assert_eq!(wrapped.minute(), 50);
        let two_days = shift_local_time(base, -2 * 24 * 60 * 60_000);
        assert_eq!(two_days.weekday(), Weekday::Saturday);
        assert_eq!(two_days.hour(), 0);
        assert_eq!(two_days.minute(), 10);
        let unchanged = shift_local_time(base, 0);
        assert_eq!(unchanged.weekday(), Weekday::Monday);
        assert_eq!(unchanged.hour(), 0);
        assert_eq!(unchanged.minute(), 10);
    }

    #[test]
    fn manifest_round_trips_and_rejects_malformed_lines() {
        let hash = InfoHash::from_bytes([0xab; 20]);
        let manifest = Manifest {
            tracker_url: "http://127.0.0.1:8080/announce/soak".to_owned(),
            tracker_route: "/announce/soak".to_owned(),
            duration_ms: 15_000,
            tracker_refresh_ms: 1_000,
            piece_length: 8_192,
            torrents: vec![ManifestTorrent {
                name: "soak-0000".to_owned(),
                info_hash: hash,
                torrent_relative: "torrents/abab.torrent".to_owned(),
            }],
        };
        let rendered = manifest.render();
        assert_eq!(Manifest::parse(&rendered), Some(manifest));
        assert!(Manifest::parse(&rendered.replace("version=1", "version=2")).is_none());
        assert!(Manifest::parse(&rendered.replace("soak-0000", "../escape")).is_none());
        assert!(Manifest::parse(&rendered.replace("duration_ms=15000", "duration_ms=0")).is_none());
        assert!(Manifest::parse(&rendered.replace("route=/announce/soak", "route=nope")).is_none());
        assert!(Manifest::parse("version=1\n").is_none());
    }

    #[test]
    fn status_round_trips_and_rejects_corruption() {
        let status = SoakStatus {
            phase: SoakPhase::Drain,
            ticks: 7,
            managed: 5,
            complete: 2,
            seeding: 2,
            downloading: 2,
            checking: 0,
            queued: 1,
            paused: 0,
            failed: 1,
            counters: SoakCounters {
                disk_faults: 3,
                disk_failures: 2,
                disk_recoveries: 2,
                clock_jumps: 4,
                pauses: 5,
                resumes: 6,
                churn_cycles: 7,
            },
            clock_offset_ms: -120_000,
        };
        let rendered = status.render();
        assert_eq!(SoakStatus::parse(&rendered), Some(status));
        assert!(SoakStatus::parse(&rendered.replace("phase=drain", "phase=weird")).is_none());
        assert!(SoakStatus::parse(&rendered.replace("ticks=7", "ticks=seven")).is_none());
        assert!(SoakStatus::parse(&rendered.replace("ticks=7\n", "")).is_none());
        assert!(SoakStatus::parse(&format!("{rendered}extra=1\n")).is_none());
        assert!(
            SoakStatus::parse(&rendered.replace("managed=5", "managed=5\nmanaged=5")).is_none()
        );
    }
}
