//! Headless terminal harness over `swarm-core`.
//!
//! `swarm-cli` drives the real engine, store, and core actor from the
//! terminal for integration/e2e tests and debugging without a UI:
//!
//! - `add`, `list`, `stats`, `pause`, `resume`, `force-start`, and `limits`
//!   operate on a persistent state directory (`--state`, defaulting to
//!   `<temp>/swarm-cli`) holding the SQLite database, engine persistence, and
//!   downloads.
//! - `scenario` is the scripted CI acceptance scenario: it creates a
//!   deterministic local torrent, seeds it over loopback, drives the complete
//!   core path until completion, verifies the downloaded bytes and core
//!   completion event, and removes its temporary workspace.
//!
//! Errors carry only stable tokens plus redacted `CoreError`/`EngineError`/
//! `StoreError` values; raw backend text and torrent names are never echoed
//! unsanitized to the terminal.

#![forbid(unsafe_code)]

mod soak;

use std::env;
use std::fmt;
use std::io::{self, Write as _};
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swarm_core::{
    AddTorrentRequest, Core, CoreError, CoreEvent, CoreOptions, MobileConditions, QueueLimits,
    SpeedLimits, SystemClock,
};
use swarm_domain::{InfoHash, MagnetLink, Rate, TorrentState};
use swarm_engine::testing::{
    KIB, TestSeeder, TestServer, TestingError, create_torrent_bytes, sha256_file,
    wait_for_pattern_file, write_pattern_file,
};
use swarm_engine::{
    EngineConfig, EngineError, LibrqbitEngine, ListenMode, RateLimits, TorrentEngine, TorrentSource,
};
use swarm_store::{SqliteStore, Store, StoreError};
use tokio::sync::broadcast;

const USAGE: &str = "\
swarm-cli - headless terminal harness over swarm-core

USAGE:
  swarm-cli [--state <DIR>] <COMMAND> [OPTIONS]

GLOBAL OPTIONS:
  --state <DIR>   State directory for SQLite, engine persistence, and downloads
                  (default: <system temp>/swarm-cli)
  --help, -h      Show this help

COMMANDS:
  add <SOURCE> [--folder <DIR>] [--force-start]
                  Add a .torrent file path, magnet link, or HTTP(S) URL
  list            List managed torrents in queue order
  stats           Sample the engine once and print current torrent statistics
  pause <HASH>    Pause a torrent by info hash
  resume <HASH>   Resume a torrent by info hash (queue-managed)
  force-start <HASH>
                  Force-start a torrent, bypassing active-slot limits
  limits [--max-downloads <N>] [--max-seeds <N>]
         [--download-bps <N>] [--upload-bps <N>]
                  Show or update queue limits and normal speed limits
  scenario        Run the loopback add-and-complete acceptance scenario
  soak [--duration <SECS>] [--torrents <N>] [--workspace <DIR>]
                  Run the soak/chaos harness (default: 259200s, 120 torrents)
  soak-worker --workspace <DIR>
                  Internal worker process spawned by `soak`

EXIT CODES:
  0 success, 1 runtime failure, 2 usage error";

const DEFAULT_STATE_DIR_NAME: &str = "swarm-cli";
const SCENARIO_TORRENT_NAME: &str = "scenario-demo";
const SCENARIO_TRACKER_KEY: &str = "scenario";
const SCENARIO_PIECE_LENGTH: u32 = 64 * 1024;
const SCENARIO_WAIT: Duration = Duration::from_secs(60);
const SCENARIO_POLL: Duration = Duration::from_millis(50);
const SCENARIO_FILES: [(&str, u64, u64); 2] = [
    ("alpha.bin", 300 * KIB, 101),
    ("nested/beta.bin", 420 * KIB, 102),
];

#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error("{0}")]
    Usage(&'static str),
    #[error("invalid {field} ({rule})")]
    InvalidInput {
        field: &'static str,
        rule: &'static str,
    },
    #[error("core error: {0}")]
    Core(#[from] CoreError),
    #[error("engine error: {0}")]
    Engine(#[from] EngineError),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("io failure during {operation}: {source}")]
    Io {
        operation: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("scenario failed during {stage} ({kind})")]
    Scenario {
        stage: &'static str,
        kind: &'static str,
    },
    #[error("soak failed during {stage} ({kind})")]
    Soak {
        stage: &'static str,
        kind: &'static str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    Add {
        source: TorrentSource,
        folder: Option<PathBuf>,
        force_start: bool,
    },
    List,
    Stats,
    Pause {
        info_hash: InfoHash,
    },
    Resume {
        info_hash: InfoHash,
    },
    ForceStart {
        info_hash: InfoHash,
    },
    Limits {
        max_downloads: Option<usize>,
        max_seeds: Option<usize>,
        download_bps: Option<u64>,
        upload_bps: Option<u64>,
    },
    Scenario,
    Soak {
        duration_secs: u64,
        torrents: usize,
        workspace: Option<PathBuf>,
    },
    SoakWorker {
        workspace: PathBuf,
    },
}

struct Invocation {
    state: Option<PathBuf>,
    command: Command,
}

enum Parsed {
    Help,
    Run(Invocation),
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Usage(message)) => {
            let _ = writeln!(io::stderr().lock(), "swarm-cli: {message}");
            ExitCode::from(2)
        }
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "swarm-cli: {error}");
            ExitCode::from(1)
        }
    }
}

async fn run() -> Result<(), CliError> {
    let mut args = env::args().skip(1);
    match parse_args(&mut args)? {
        Parsed::Help => write_line(format_args!("{USAGE}")),
        Parsed::Run(Invocation { state, command }) => match command {
            Command::Scenario => run_scenario().await,
            Command::Soak {
                duration_secs,
                torrents,
                workspace,
            } => soak::run_soak(duration_secs, torrents, workspace).await,
            Command::SoakWorker { workspace } => soak::run_soak_worker(workspace).await,
            other => run_command(state, other).await,
        },
    }
}

fn parse_args(args: &mut impl Iterator<Item = String>) -> Result<Parsed, CliError> {
    let mut state: Option<PathBuf> = None;
    let mut command_word: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" | "help" => return Ok(Parsed::Help),
            "--state" => {
                if state.is_some() {
                    return Err(CliError::Usage("--state may be given only once"));
                }
                state = Some(PathBuf::from(next_value(args, "--state")?));
            }
            _ if arg.starts_with('-') => {
                return Err(CliError::Usage("unknown global option; run --help"));
            }
            _ => {
                command_word = Some(arg);
                break;
            }
        }
    }
    let Some(word) = command_word else {
        return Err(CliError::Usage("missing command; run --help"));
    };
    let command = parse_command(&word, args)?;
    Ok(Parsed::Run(Invocation { state, command }))
}

fn parse_command(word: &str, args: &mut impl Iterator<Item = String>) -> Result<Command, CliError> {
    match word {
        "add" => parse_add(args),
        "list" => {
            expect_no_args(args)?;
            Ok(Command::List)
        }
        "stats" => {
            expect_no_args(args)?;
            Ok(Command::Stats)
        }
        "pause" => Ok(Command::Pause {
            info_hash: parse_hash_arg(args)?,
        }),
        "resume" => Ok(Command::Resume {
            info_hash: parse_hash_arg(args)?,
        }),
        "force-start" => Ok(Command::ForceStart {
            info_hash: parse_hash_arg(args)?,
        }),
        "limits" => parse_limits(args),
        "scenario" => {
            expect_no_args(args)?;
            Ok(Command::Scenario)
        }
        "soak" => parse_soak(args),
        "soak-worker" => parse_soak_worker(args),
        _ => Err(CliError::Usage("unknown command; run --help")),
    }
}

fn parse_add(args: &mut impl Iterator<Item = String>) -> Result<Command, CliError> {
    let mut raw_source: Option<String> = None;
    let mut folder: Option<PathBuf> = None;
    let mut force_start = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--folder" => {
                if folder.is_some() {
                    return Err(CliError::Usage("--folder may be given only once"));
                }
                folder = Some(PathBuf::from(next_value(args, "--folder")?));
            }
            "--force-start" => force_start = true,
            _ if arg.starts_with('-') => {
                return Err(CliError::Usage("unknown option for add; run --help"));
            }
            _ => {
                if raw_source.is_some() {
                    return Err(CliError::Usage("add accepts exactly one source"));
                }
                raw_source = Some(arg);
            }
        }
    }
    let Some(raw_source) = raw_source else {
        return Err(CliError::Usage(
            "add requires a .torrent path, magnet, or URL",
        ));
    };
    let source = parse_source(&raw_source)?;
    Ok(Command::Add {
        source,
        folder,
        force_start,
    })
}

fn parse_source(input: &str) -> Result<TorrentSource, CliError> {
    if input.starts_with("magnet:") {
        let link = MagnetLink::parse(input).map_err(|_| CliError::InvalidInput {
            field: "source",
            rule: "magnet",
        })?;
        return Ok(TorrentSource::Magnet(link));
    }
    if input.starts_with("http://") || input.starts_with("https://") {
        return Ok(TorrentSource::Url(input.to_owned()));
    }
    let bytes = std::fs::read(input).map_err(|source| CliError::Io {
        operation: "read torrent file",
        source,
    })?;
    if bytes.is_empty() {
        return Err(CliError::InvalidInput {
            field: "source",
            rule: "empty_file",
        });
    }
    Ok(TorrentSource::TorrentFile(bytes))
}

fn parse_hash_arg(args: &mut impl Iterator<Item = String>) -> Result<InfoHash, CliError> {
    let Some(value) = args.next() else {
        return Err(CliError::Usage("missing info hash; run --help"));
    };
    if args.next().is_some() {
        return Err(CliError::Usage("expected exactly one info hash"));
    }
    value
        .parse::<InfoHash>()
        .map_err(|_| CliError::InvalidInput {
            field: "info_hash",
            rule: "invalid",
        })
}

fn parse_limits(args: &mut impl Iterator<Item = String>) -> Result<Command, CliError> {
    let mut max_downloads: Option<usize> = None;
    let mut max_seeds: Option<usize> = None;
    let mut download_bps: Option<u64> = None;
    let mut upload_bps: Option<u64> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--max-downloads" => {
                let value = next_value(args, "--max-downloads")?;
                let parsed = parse_number::<usize>(&value, "--max-downloads")?;
                set_once(&mut max_downloads, parsed, "--max-downloads")?;
            }
            "--max-seeds" => {
                let value = next_value(args, "--max-seeds")?;
                let parsed = parse_number::<usize>(&value, "--max-seeds")?;
                set_once(&mut max_seeds, parsed, "--max-seeds")?;
            }
            "--download-bps" => {
                let value = next_value(args, "--download-bps")?;
                let parsed = parse_number::<u64>(&value, "--download-bps")?;
                set_once(&mut download_bps, parsed, "--download-bps")?;
            }
            "--upload-bps" => {
                let value = next_value(args, "--upload-bps")?;
                let parsed = parse_number::<u64>(&value, "--upload-bps")?;
                set_once(&mut upload_bps, parsed, "--upload-bps")?;
            }
            _ => return Err(CliError::Usage("unknown option for limits; run --help")),
        }
    }
    Ok(Command::Limits {
        max_downloads,
        max_seeds,
        download_bps,
        upload_bps,
    })
}

fn parse_soak(args: &mut impl Iterator<Item = String>) -> Result<Command, CliError> {
    let mut duration: Option<u64> = None;
    let mut torrents: Option<usize> = None;
    let mut workspace: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--duration" => {
                let value = next_value(args, "--duration")?;
                let parsed = parse_number::<u64>(&value, "--duration")?;
                set_once(&mut duration, parsed, "--duration")?;
            }
            "--torrents" => {
                let value = next_value(args, "--torrents")?;
                let parsed = parse_number::<usize>(&value, "--torrents")?;
                set_once(&mut torrents, parsed, "--torrents")?;
            }
            "--workspace" => {
                let value = next_value(args, "--workspace")?;
                set_once(&mut workspace, PathBuf::from(value), "--workspace")?;
            }
            _ if arg.starts_with('-') => {
                return Err(CliError::Usage("unknown option for soak; run --help"));
            }
            _ => return Err(CliError::Usage("soak takes no positional arguments")),
        }
    }
    let duration_secs = duration.unwrap_or(soak::DEFAULT_SOAK_DURATION_SECS);
    if !(soak::MIN_SOAK_DURATION_SECS..=soak::MAX_SOAK_DURATION_SECS).contains(&duration_secs) {
        return Err(CliError::InvalidInput {
            field: "duration",
            rule: "out_of_range",
        });
    }
    let torrents = torrents.unwrap_or(soak::DEFAULT_SOAK_TORRENTS);
    if !(1..=soak::MAX_SOAK_TORRENTS).contains(&torrents) {
        return Err(CliError::InvalidInput {
            field: "torrents",
            rule: "out_of_range",
        });
    }
    Ok(Command::Soak {
        duration_secs,
        torrents,
        workspace,
    })
}

fn parse_soak_worker(args: &mut impl Iterator<Item = String>) -> Result<Command, CliError> {
    let mut workspace: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--workspace" => {
                let value = next_value(args, "--workspace")?;
                set_once(&mut workspace, PathBuf::from(value), "--workspace")?;
            }
            _ if arg.starts_with('-') => {
                return Err(CliError::Usage(
                    "unknown option for soak-worker; run --help",
                ));
            }
            _ => return Err(CliError::Usage("soak-worker takes no positional arguments")),
        }
    }
    let Some(workspace) = workspace else {
        return Err(CliError::Usage("soak-worker requires --workspace"));
    };
    Ok(Command::SoakWorker { workspace })
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &'static str) -> Result<(), CliError> {
    if slot.is_some() {
        return Err(CliError::InvalidInput {
            field: flag,
            rule: "duplicate",
        });
    }
    *slot = Some(value);
    Ok(())
}

fn parse_number<T: std::str::FromStr>(value: &str, field: &'static str) -> Result<T, CliError> {
    value.parse::<T>().map_err(|_| CliError::InvalidInput {
        field,
        rule: "invalid_number",
    })
}

fn next_value(
    args: &mut impl Iterator<Item = String>,
    flag: &'static str,
) -> Result<String, CliError> {
    match args.next() {
        Some(value) if !value.is_empty() => Ok(value),
        Some(_) => Err(CliError::InvalidInput {
            field: flag,
            rule: "empty",
        }),
        None => Err(CliError::InvalidInput {
            field: flag,
            rule: "missing",
        }),
    }
}

fn expect_no_args(args: &mut impl Iterator<Item = String>) -> Result<(), CliError> {
    if args.next().is_some() {
        return Err(CliError::Usage("command accepts no arguments"));
    }
    Ok(())
}

fn resolve_absolute(input: PathBuf, field: &'static str) -> Result<PathBuf, CliError> {
    if input.as_os_str().is_empty() {
        return Err(CliError::InvalidInput {
            field,
            rule: "empty",
        });
    }
    if input
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(CliError::InvalidInput {
            field,
            rule: "parent_dir",
        });
    }
    if input.is_absolute() {
        return Ok(input);
    }
    let cwd = env::current_dir().map_err(|source| CliError::Io {
        operation: "read current directory",
        source,
    })?;
    Ok(cwd.join(input))
}

fn resolve_state_dir(input: Option<PathBuf>) -> Result<PathBuf, CliError> {
    let raw = input.unwrap_or_else(|| env::temp_dir().join(DEFAULT_STATE_DIR_NAME));
    resolve_absolute(raw, "state")
}

fn safe_text(input: &str) -> String {
    input
        .chars()
        .map(|ch| if ch.is_control() { '\u{fffd}' } else { ch })
        .collect()
}

fn write_line(args: fmt::Arguments<'_>) -> Result<(), CliError> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{args}").map_err(|source| CliError::Io {
        operation: "write stdout",
        source,
    })
}

async fn open_core(state_dir: &Path) -> Result<Core, CliError> {
    let database = state_dir.join("swarm.sqlite3");
    let downloads = state_dir.join("downloads");
    let engine_dir = state_dir.join("engine");
    for directory in [state_dir, downloads.as_path(), engine_dir.as_path()] {
        std::fs::create_dir_all(directory).map_err(|source| CliError::Io {
            operation: "create state directory",
            source,
        })?;
    }
    let store = SqliteStore::open(&database).await?;
    let mut config = EngineConfig::new(&downloads);
    config.persistence_dir = Some(engine_dir);
    let engine = LibrqbitEngine::start(config).await?;
    let engine: Arc<dyn TorrentEngine> = Arc::new(engine);
    let store: Arc<dyn Store> = Arc::new(store);
    let clock = Arc::new(SystemClock::new());
    let (core, _report) =
        match Core::start(engine.clone(), store, clock, CoreOptions::default()).await {
            Ok(started) => started,
            Err(error) => {
                drop(engine.shutdown().await);
                return Err(CliError::Core(error));
            }
        };
    // The CLI is a desktop harness: no mobile transfer restrictions apply, and
    // the core's fail-closed initial conditions would otherwise keep every
    // torrent paused on unknown storage.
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

async fn run_command(state: Option<PathBuf>, command: Command) -> Result<(), CliError> {
    let state_dir = resolve_state_dir(state)?;
    let core = open_core(&state_dir).await?;
    let outcome = execute(&core, command).await;
    let shutdown = core.shutdown().await;
    match outcome {
        Err(error) => {
            drop(shutdown);
            Err(error)
        }
        Ok(()) => shutdown.map_err(CliError::Core),
    }
}

async fn execute(core: &Core, command: Command) -> Result<(), CliError> {
    match command {
        Command::Add {
            source,
            folder,
            force_start,
        } => {
            let folder = match folder {
                Some(path) => Some(resolve_absolute(path, "folder")?),
                None => None,
            };
            let mut request = AddTorrentRequest::new(source);
            request.output_folder = folder;
            request.force_start = force_start;
            let snapshot = core.add(request).await?;
            write_line(format_args!(
                "added {} state={} queue={} name={}",
                snapshot.info_hash,
                snapshot.state,
                snapshot.queue_position,
                safe_text(&snapshot.name)
            ))
        }
        Command::List => {
            let entries = core.list().await?;
            if entries.is_empty() {
                return write_line(format_args!("list: empty"));
            }
            for snapshot in entries {
                write_line(format_args!(
                    "torrent {} state={} queue={} progress={}/{} force_start={} name={}",
                    snapshot.info_hash,
                    snapshot.state,
                    snapshot.queue_position,
                    snapshot.stats.progress_bytes.get(),
                    snapshot.stats.total_bytes.get(),
                    snapshot.force_start,
                    safe_text(&snapshot.name)
                ))?;
            }
            Ok(())
        }
        Command::Stats => {
            let entries = core.sample().await?;
            if entries.is_empty() {
                return write_line(format_args!("stats: empty"));
            }
            for snapshot in entries {
                write_line(format_args!(
                    "stats {} state={} progress={} total={} down_bps={} up_bps={} uploaded={} force_start={} seed_goal_reached={} name={}",
                    snapshot.info_hash,
                    snapshot.state,
                    snapshot.stats.progress_bytes.get(),
                    snapshot.stats.total_bytes.get(),
                    snapshot.stats.download_speed_bps.get(),
                    snapshot.stats.upload_speed_bps.get(),
                    snapshot.stats.uploaded_bytes.get(),
                    snapshot.force_start,
                    snapshot.seed_goal_reached,
                    safe_text(&snapshot.name)
                ))?;
            }
            Ok(())
        }
        Command::Pause { info_hash } => {
            let snapshot = core.pause(info_hash).await?;
            write_line(format_args!(
                "paused {} state={} queue={}",
                snapshot.info_hash, snapshot.state, snapshot.queue_position
            ))
        }
        Command::Resume { info_hash } => {
            let snapshot = core.resume(info_hash).await?;
            write_line(format_args!(
                "resumed {} state={} queue={}",
                snapshot.info_hash, snapshot.state, snapshot.queue_position
            ))
        }
        Command::ForceStart { info_hash } => {
            let snapshot = core.force_start(info_hash).await?;
            write_line(format_args!(
                "force-started {} state={} queue={}",
                snapshot.info_hash, snapshot.state, snapshot.queue_position
            ))
        }
        Command::Limits {
            max_downloads,
            max_seeds,
            download_bps,
            upload_bps,
        } => apply_limits(core, max_downloads, max_seeds, download_bps, upload_bps).await,
        Command::Scenario => Err(CliError::Usage("scenario takes no state directory")),
        Command::Soak { .. } | Command::SoakWorker { .. } => Err(CliError::Usage(
            "soak commands manage their own state directory",
        )),
    }
}

async fn apply_limits(
    core: &Core,
    max_downloads: Option<usize>,
    max_seeds: Option<usize>,
    download_bps: Option<u64>,
    upload_bps: Option<u64>,
) -> Result<(), CliError> {
    let mut settings = core.settings().await?;
    if max_downloads.is_some() || max_seeds.is_some() {
        let queue = QueueLimits::new(
            max_downloads.unwrap_or(settings.queue.max_active_downloads),
            max_seeds.unwrap_or(settings.queue.max_active_seeds),
        );
        settings = core.set_queue_limits(queue).await?;
    }
    if download_bps.is_some() || upload_bps.is_some() {
        let mut speed = settings.speed.clone();
        speed.normal = SpeedLimits::new(
            Rate::new(download_bps.unwrap_or(speed.normal.download_bps.get())),
            Rate::new(upload_bps.unwrap_or(speed.normal.upload_bps.get())),
        );
        settings = core.set_speed_settings(speed).await?;
    }
    write_line(format_args!(
        "limits queue max_active_downloads={} max_active_seeds={}",
        settings.queue.max_active_downloads, settings.queue.max_active_seeds
    ))?;
    write_line(format_args!(
        "limits speed download_bps={} upload_bps={}",
        settings.speed.normal.download_bps.get(),
        settings.speed.normal.upload_bps.get()
    ))
}

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn create() -> Result<Self, CliError> {
        let base = env::temp_dir();
        let pid = std::process::id();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        for attempt in 0..32_u32 {
            let candidate = base.join(format!("swarm-cli-{pid}-{stamp}-{attempt}"));
            match std::fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(source) => {
                    return Err(CliError::Io {
                        operation: "create scenario workspace",
                        source,
                    });
                }
            }
        }
        Err(CliError::Io {
            operation: "create scenario workspace",
            source: io::Error::new(
                io::ErrorKind::AlreadyExists,
                "no free scenario workspace name",
            ),
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.path));
    }
}

fn testing_error_kind(error: &TestingError) -> &'static str {
    match error {
        TestingError::Io { .. } => "io",
        TestingError::Server { .. } => "server",
        TestingError::LockPoisoned { .. } => "lock",
        TestingError::Engine { .. } => "engine",
        TestingError::Backend { .. } => "backend",
        TestingError::Timeout { .. } => "timeout",
        TestingError::UnexpectedState { .. } => "state",
        TestingError::InvalidInput { .. } => "input",
        TestingError::HashMismatch { .. } => "hash",
        _ => "other",
    }
}

fn scenario_error(stage: &'static str, error: &TestingError) -> CliError {
    CliError::Scenario {
        stage,
        kind: testing_error_kind(error),
    }
}

async fn run_scenario() -> Result<(), CliError> {
    let workspace = TempWorkspace::create()?;
    let mut server = match TestServer::start().await {
        Ok(server) => server,
        Err(error) => return Err(scenario_error("start_server", &error)),
    };
    let outcome = scenario_with_server(&workspace, &mut server).await;
    server.stop().await;
    outcome
}

async fn scenario_with_server(
    workspace: &TempWorkspace,
    server: &mut TestServer,
) -> Result<(), CliError> {
    let seed_dir = workspace.path().join("seed").join(SCENARIO_TORRENT_NAME);
    for (relative, len, seed) in SCENARIO_FILES {
        write_pattern_file(&seed_dir.join(relative), len, seed)
            .map_err(|error| scenario_error("write_seed_file", &error))?;
    }
    let tracker = server.tracker_url(SCENARIO_TRACKER_KEY);
    let created = create_torrent_bytes(
        &seed_dir,
        Some(SCENARIO_TORRENT_NAME),
        vec![tracker],
        SCENARIO_PIECE_LENGTH,
    )
    .await
    .map_err(|error| scenario_error("create_torrent", &error))?;
    let mut seeder = match TestSeeder::start(created.bytes.clone(), &created.output_folder).await {
        Ok(seeder) => seeder,
        Err(error) => return Err(scenario_error("start_seeder", &error)),
    };
    let outcome = scenario_with_seeder(workspace, &seed_dir, &created, server, &seeder).await;
    seeder.stop().await;
    outcome
}

async fn scenario_with_seeder(
    workspace: &TempWorkspace,
    seed_dir: &Path,
    created: &swarm_engine::testing::CreatedTorrent,
    server: &TestServer,
    seeder: &TestSeeder,
) -> Result<(), CliError> {
    let tracker_route = TestServer::tracker_route(SCENARIO_TRACKER_KEY);
    server
        .set_peers(&tracker_route, vec![seeder.listen_addr()])
        .map_err(|error| scenario_error("configure_tracker", &error))?;

    let download_root = workspace.path().join("downloads");
    let mut config = EngineConfig::new(&download_root);
    config.listen_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    config.listen_mode = ListenMode::TcpOnly;
    config.enable_dht = false;
    config.enable_local_discovery = false;
    config.enable_upnp = false;
    config.rate_limits = RateLimits::UNLIMITED;
    let engine = LibrqbitEngine::start(config).await?;
    let store = SqliteStore::open(workspace.path().join("swarm.sqlite3")).await?;
    let engine: Arc<dyn TorrentEngine> = Arc::new(engine);
    let store: Arc<dyn Store> = Arc::new(store);
    let clock = Arc::new(SystemClock::new());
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
    let outcome = scenario_work(&core, seed_dir, created, &download_root).await;
    let shutdown = core.shutdown().await;
    match outcome {
        Err(error) => {
            drop(shutdown);
            Err(error)
        }
        Ok(()) => shutdown.map_err(CliError::Core),
    }
}

async fn scenario_work(
    core: &Core,
    seed_dir: &Path,
    created: &swarm_engine::testing::CreatedTorrent,
    download_root: &Path,
) -> Result<(), CliError> {
    let started = tokio::time::Instant::now();
    let mut events = core.subscribe();
    let request = AddTorrentRequest::new(TorrentSource::TorrentFile(created.bytes.to_vec()));
    let added = core.add(request).await?;
    write_line(format_args!(
        "scenario: added {} state={} queue={} name={}",
        added.info_hash,
        added.state,
        added.queue_position,
        safe_text(&added.name)
    ))?;
    if added.info_hash != created.info_hash {
        return Err(CliError::Scenario {
            stage: "add",
            kind: "info_hash_mismatch",
        });
    }
    if !added.output_folder.starts_with(download_root) {
        return Err(CliError::Scenario {
            stage: "add",
            kind: "output_folder",
        });
    }

    let deadline = tokio::time::Instant::now() + SCENARIO_WAIT;
    let mut completed_event = false;
    let finished = loop {
        let snapshots = core.sample().await?;
        drain_core_events(&mut events, added.info_hash, &mut completed_event);
        let current = snapshots
            .iter()
            .find(|candidate| candidate.info_hash == added.info_hash)
            .cloned();
        match current {
            Some(snapshot) if snapshot.state == TorrentState::Failed => {
                return Err(CliError::Scenario {
                    stage: "wait_completion",
                    kind: "torrent_failed",
                });
            }
            Some(snapshot)
                if snapshot.state == TorrentState::Seeding
                    && snapshot.stats.finished
                    && snapshot.stats.progress_bytes == snapshot.stats.total_bytes =>
            {
                break snapshot;
            }
            _ => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(CliError::Scenario {
                stage: "wait_completion",
                kind: "timeout",
            });
        }
        tokio::time::sleep(SCENARIO_POLL).await;
    };
    if !completed_event {
        return Err(CliError::Scenario {
            stage: "completion_event",
            kind: "missing",
        });
    }
    let elapsed = started.elapsed();
    write_line(format_args!(
        "scenario: completed {} elapsed_ms={} bytes={}",
        finished.info_hash,
        elapsed.as_millis(),
        finished.stats.progress_bytes.get()
    ))?;

    for (relative, len, seed) in SCENARIO_FILES {
        let output = finished.output_folder.join(relative);
        wait_for_pattern_file(
            &output,
            len,
            seed,
            SCENARIO_WAIT,
            "scenario downloaded file",
        )
        .await
        .map_err(|error| scenario_error("verify_content", &error))?;
        let expected_hash = sha256_file(&seed_dir.join(relative))
            .await
            .map_err(|error| scenario_error("hash_seed_file", &error))?;
        let actual_hash = sha256_file(&output)
            .await
            .map_err(|error| scenario_error("hash_output_file", &error))?;
        if expected_hash != actual_hash {
            return Err(CliError::Scenario {
                stage: "verify_hash",
                kind: "mismatch",
            });
        }
        write_line(format_args!(
            "scenario: verified {relative} bytes={len} sha256={actual_hash}"
        ))?;
    }
    write_line(format_args!("scenario: PASS"))
}

fn drain_core_events(
    receiver: &mut broadcast::Receiver<CoreEvent>,
    info_hash: InfoHash,
    completed_event: &mut bool,
) {
    loop {
        match receiver.try_recv() {
            Ok(CoreEvent::TorrentCompleted {
                info_hash: completed_hash,
                ..
            }) if completed_hash == info_hash => *completed_event = true,
            Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(broadcast::error::TryRecvError::Empty | broadcast::error::TryRecvError::Closed) => {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &[&str]) -> Result<Parsed, CliError> {
        let mut args = raw.iter().map(|value| (*value).to_owned());
        parse_args(&mut args)
    }

    #[test]
    fn parses_help_and_reports_usage_errors() {
        assert!(matches!(parse(&["--help"]), Ok(Parsed::Help)));
        assert!(matches!(parse(&["-h"]), Ok(Parsed::Help)));
        assert!(matches!(parse(&["help"]), Ok(Parsed::Help)));
        assert!(matches!(parse(&[]), Err(CliError::Usage(_))));
        assert!(matches!(parse(&["bogus"]), Err(CliError::Usage(_))));
        assert!(matches!(
            parse(&["--state"]),
            Err(CliError::InvalidInput {
                field: "--state",
                rule: "missing"
            })
        ));
        assert!(matches!(
            parse(&["--state", "a", "--state", "b", "list"]),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(parse(&["list", "extra"]), Err(CliError::Usage(_))));
    }

    #[test]
    fn parses_add_sources_and_options() {
        let url = "https://example.invalid/demo.torrent";
        let Some(Parsed::Run(invocation)) = parse(&["add", url, "--force-start"]).ok() else {
            panic!("add url should parse");
        };
        assert_eq!(invocation.state, None);
        assert_eq!(
            invocation.command,
            Command::Add {
                source: TorrentSource::Url(url.to_owned()),
                folder: None,
                force_start: true,
            }
        );

        let magnet = "magnet:?xt=urn:btih:0000000000000000000000000000000000000000";
        let Some(Parsed::Run(invocation)) = parse(&[
            "--state",
            "relative/state",
            "add",
            "--folder",
            "out",
            magnet,
        ])
        .ok() else {
            panic!("add magnet should parse");
        };
        assert_eq!(invocation.state, Some(PathBuf::from("relative/state")));
        match invocation.command {
            Command::Add {
                source: TorrentSource::Magnet(link),
                folder,
                force_start,
            } => {
                assert_eq!(link.info_hash(), InfoHash::from_bytes([0; 20]));
                assert_eq!(folder, Some(PathBuf::from("out")));
                assert!(!force_start);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        assert!(matches!(parse(&["add"]), Err(CliError::Usage(_))));
        assert!(matches!(
            parse(&["add", "a.torrent", "b.torrent"]),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse(&["add", "x.torrent", "--folder"]),
            Err(CliError::InvalidInput {
                field: "--folder",
                rule: "missing"
            })
        ));
        assert!(matches!(
            parse(&["add", "magnet:?xt=urn:btih:short"]),
            Err(CliError::InvalidInput {
                field: "source",
                rule: "magnet"
            })
        ));
    }

    #[test]
    fn parses_hash_and_limit_commands() {
        let hash_text = "00000000000000000000000000000000000000ff";
        assert_eq!(
            parse(&["pause", hash_text])
                .ok()
                .map(|parsed| match parsed {
                    Parsed::Run(invocation) => invocation.command,
                    Parsed::Help => Command::List,
                }),
            Some(Command::Pause {
                info_hash: InfoHash::from_bytes([
                    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff
                ])
            })
        );
        assert!(matches!(
            parse(&["resume", "not-a-hash"]),
            Err(CliError::InvalidInput {
                field: "info_hash",
                rule: "invalid"
            })
        ));
        assert!(matches!(parse(&["force-start"]), Err(CliError::Usage(_))));
        assert!(matches!(
            parse(&["pause", hash_text, "extra"]),
            Err(CliError::Usage(_))
        ));

        let Some(Parsed::Run(invocation)) = parse(&[
            "limits",
            "--max-downloads",
            "2",
            "--max-seeds",
            "4",
            "--download-bps",
            "1000",
            "--upload-bps",
            "500",
        ])
        .ok() else {
            panic!("limits should parse");
        };
        assert_eq!(
            invocation.command,
            Command::Limits {
                max_downloads: Some(2),
                max_seeds: Some(4),
                download_bps: Some(1000),
                upload_bps: Some(500),
            }
        );
        assert!(matches!(
            parse(&["limits", "--max-downloads", "x"]),
            Err(CliError::InvalidInput {
                field: "--max-downloads",
                rule: "invalid_number"
            })
        ));
        assert!(matches!(
            parse(&["limits", "--max-seeds", "1", "--max-seeds", "2"]),
            Err(CliError::InvalidInput {
                field: "--max-seeds",
                rule: "duplicate"
            })
        ));
        assert!(matches!(
            parse(&["limits", "--bogus"]),
            Err(CliError::Usage(_))
        ));
    }

    #[test]
    fn parses_soak_and_worker_commands() {
        let Some(Parsed::Run(invocation)) = parse(&["soak"]).ok() else {
            panic!("soak defaults should parse");
        };
        assert_eq!(
            invocation.command,
            Command::Soak {
                duration_secs: soak::DEFAULT_SOAK_DURATION_SECS,
                torrents: soak::DEFAULT_SOAK_TORRENTS,
                workspace: None,
            }
        );
        let Some(Parsed::Run(invocation)) = parse(&[
            "soak",
            "--duration",
            "15",
            "--torrents",
            "4",
            "--workspace",
            "soak-out",
        ])
        .ok() else {
            panic!("soak options should parse");
        };
        assert_eq!(
            invocation.command,
            Command::Soak {
                duration_secs: 15,
                torrents: 4,
                workspace: Some(PathBuf::from("soak-out")),
            }
        );
        assert!(matches!(
            parse(&["soak", "--duration", "9"]),
            Err(CliError::InvalidInput {
                field: "duration",
                rule: "out_of_range"
            })
        ));
        assert!(matches!(
            parse(&["soak", "--torrents", "0"]),
            Err(CliError::InvalidInput {
                field: "torrents",
                rule: "out_of_range"
            })
        ));
        assert!(matches!(
            parse(&["soak", "--duration", "10", "--duration", "11"]),
            Err(CliError::InvalidInput {
                field: "--duration",
                rule: "duplicate"
            })
        ));
        assert!(matches!(
            parse(&["soak", "--bogus"]),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(parse(&["soak", "extra"]), Err(CliError::Usage(_))));
        assert!(matches!(parse(&["soak-worker"]), Err(CliError::Usage(_))));
        assert!(matches!(
            parse(&["soak-worker", "--workspace", "dir", "--workspace", "dir2"]),
            Err(CliError::InvalidInput {
                field: "--workspace",
                rule: "duplicate"
            })
        ));
        let Some(Parsed::Run(invocation)) = parse(&["soak-worker", "--workspace", "dir"]).ok()
        else {
            panic!("soak-worker should parse");
        };
        assert_eq!(
            invocation.command,
            Command::SoakWorker {
                workspace: PathBuf::from("dir"),
            }
        );
    }

    #[test]
    fn sanitizes_control_characters_in_display_text() {
        assert_eq!(safe_text("plain name"), "plain name");
        assert_eq!(
            safe_text("line\nbreak\tbell\u{7}"),
            "line\u{fffd}break\u{fffd}bell\u{fffd}"
        );
    }

    #[test]
    fn rejects_parent_directory_state_paths() {
        assert!(matches!(
            resolve_absolute(PathBuf::from("../state"), "state"),
            Err(CliError::InvalidInput {
                field: "state",
                rule: "parent_dir"
            })
        ));
        assert!(matches!(
            resolve_absolute(PathBuf::from(""), "state"),
            Err(CliError::InvalidInput {
                field: "state",
                rule: "empty"
            })
        ));
        let absolute = env::temp_dir().join("swarm-cli-test-state");
        let resolved = resolve_absolute(absolute.clone(), "state").expect("absolute path resolves");
        assert_eq!(resolved, absolute);
    }
}
