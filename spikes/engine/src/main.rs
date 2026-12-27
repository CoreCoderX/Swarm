//! T0.2 engine evaluation harness around librqbit 9.x.
//!
//! Subcommands:
//!   local  <workdir> <report.json>
//!   scale  <workdir> <report.json>
//!   persist <workdir> <report.json>
//!   public <workdir> <report.json>
//!   seed   <workdir> <report.json> [starve_connections] [timeout_ms] [max_pending]
//!   serve  <workdir> <report.json> [size_mib] [hold_seconds] [advertise_host]
//!   persist-child-check    <torrent> <data> <persist> <fastresume> <hold_ms>
//!   persist-child-seeder   <torrent> <data> <hold_ms>
//!   persist-child-leecher  <torrent> <data> <persist> <limit_bps> <hold_ms>
//!   persist-child-resume   <data> <persist> <hold_ms>

mod local;
mod persist;
mod public;
mod scale;
mod serve;
mod util;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;

fn arg<'a>(args: &'a [String], index: usize, name: &str) -> Result<&'a str> {
    args.get(index)
        .map(String::as_str)
        .with_context(|| format!("missing argument: {name}"))
}

fn parse_u64_arg(args: &[String], index: usize, name: &str) -> Result<u64> {
    arg(args, index, name)?
        .parse::<u64>()
        .with_context(|| format!("invalid integer for {name}"))
}

fn parse_u32_arg(args: &[String], index: usize, name: &str) -> Result<u32> {
    arg(args, index, name)?
        .parse::<u32>()
        .with_context(|| format!("invalid integer for {name}"))
}

fn optional_u64_arg(args: &[String], index: usize, name: &str) -> Result<Option<u64>> {
    match args.get(index) {
        Some(raw) => raw
            .parse::<u64>()
            .map(Some)
            .with_context(|| format!("invalid integer for {name}")),
        None => Ok(None),
    }
}

fn parse_bool_arg(args: &[String], index: usize, name: &str) -> Result<bool> {
    match arg(args, index, name)? {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        other => bail!("invalid boolean for {name}: {other}"),
    }
}

fn write_report(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let body = serde_json::to_string_pretty(value).context("failed to serialize report")?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body).with_context(|| format!("failed to write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("failed to replace {}", path.display()))?;
    let ok = value.get("ok").and_then(Value::as_bool);
    tracing::info!(report = %path.display(), ok = ?ok, "report written");
    if ok == Some(false) {
        let stage = value
            .get("failed_stage")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let error = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        tracing::warn!(stage, error, "scenario finished with a recorded failure");
    }
    Ok(())
}

async fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        bail!(
            "usage: engine-spike <local|scale|persist|public|seed|serve> <workdir> <report.json> or a persist-child-* subcommand"
        );
    };
    match command {
        "local" => {
            let workdir = std::path::absolute(arg(&args, 1, "workdir")?)?;
            let report = PathBuf::from(arg(&args, 2, "report")?);
            let value = local::run_local(&workdir).await?;
            write_report(&report, &value)?;
        }
        "scale" => {
            let workdir = std::path::absolute(arg(&args, 1, "workdir")?)?;
            let report = PathBuf::from(arg(&args, 2, "report")?);
            let value = scale::run_scale(&workdir).await?;
            write_report(&report, &value)?;
        }
        "persist" => {
            let workdir = std::path::absolute(arg(&args, 1, "workdir")?)?;
            let report = PathBuf::from(arg(&args, 2, "report")?);
            let value = persist::run_persist(&workdir).await?;
            write_report(&report, &value)?;
        }
        "public" => {
            let workdir = std::path::absolute(arg(&args, 1, "workdir")?)?;
            let report = PathBuf::from(arg(&args, 2, "report")?);
            let value = public::run_public(&workdir).await?;
            write_report(&report, &value)?;
        }
        "seed" => {
            let workdir = std::path::absolute(arg(&args, 1, "workdir")?)?;
            let report = PathBuf::from(arg(&args, 2, "report")?);
            let starve = optional_u64_arg(&args, 3, "starve_connections")?.unwrap_or(0);
            let starve = usize::try_from(starve).context("starve_connections out of range")?;
            let timeout_ms = optional_u64_arg(&args, 4, "timeout_ms")?.unwrap_or(300_000);
            let max_pending = optional_u64_arg(&args, 5, "max_pending")?.unwrap_or(256);
            let max_pending = usize::try_from(max_pending).context("max_pending out of range")?;
            let value = public::run_seed(
                &workdir,
                starve,
                Duration::from_millis(timeout_ms),
                max_pending,
            )
            .await?;
            write_report(&report, &value)?;
        }
        "serve" => {
            let workdir = std::path::absolute(arg(&args, 1, "workdir")?)?;
            let report = PathBuf::from(arg(&args, 2, "report")?);
            let size_mib = optional_u64_arg(&args, 3, "size_mib")?.unwrap_or(64);
            let hold_seconds = optional_u64_arg(&args, 4, "hold_seconds")?.unwrap_or(600);
            let advertise_host = args.get(5).map(String::as_str).unwrap_or("10.0.2.2");
            let value = serve::run_serve(
                &workdir,
                size_mib,
                Duration::from_secs(hold_seconds),
                advertise_host,
            )
            .await?;
            write_report(&report, &value)?;
        }
        "persist-child-check" => {
            let torrent = PathBuf::from(arg(&args, 1, "torrent")?);
            let data = PathBuf::from(arg(&args, 2, "data")?);
            let persist = PathBuf::from(arg(&args, 3, "persist")?);
            let fastresume = parse_bool_arg(&args, 4, "fastresume")?;
            let hold_ms = parse_u64_arg(&args, 5, "hold_ms")?;
            persist::child_check(&torrent, &data, &persist, fastresume, hold_ms).await?;
        }
        "persist-child-seeder" => {
            let torrent = PathBuf::from(arg(&args, 1, "torrent")?);
            let data = PathBuf::from(arg(&args, 2, "data")?);
            let hold_ms = parse_u64_arg(&args, 3, "hold_ms")?;
            persist::child_seeder(&torrent, &data, hold_ms).await?;
        }
        "persist-child-leecher" => {
            let torrent = PathBuf::from(arg(&args, 1, "torrent")?);
            let data = PathBuf::from(arg(&args, 2, "data")?);
            let persist = PathBuf::from(arg(&args, 3, "persist")?);
            let limit_bps = parse_u32_arg(&args, 4, "limit_bps")?;
            let hold_ms = parse_u64_arg(&args, 5, "hold_ms")?;
            persist::child_leecher(&torrent, &data, &persist, limit_bps, hold_ms).await?;
        }
        "persist-child-resume" => {
            let data = PathBuf::from(arg(&args, 1, "data")?);
            let persist = PathBuf::from(arg(&args, 2, "persist")?);
            let hold_ms = parse_u64_arg(&args, 3, "hold_ms")?;
            persist::child_resume(&data, &persist, hold_ms).await?;
        }
        other => bail!("unknown subcommand: {other}"),
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    util::init_tracing();
    if let Err(error) = run().await {
        tracing::error!("harness failed: {error:#}");
        std::process::exit(1);
    }
}
