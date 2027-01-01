//! `xtask` command-line entry point.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use xtask::{hygiene, policy, secrets};

const USAGE: &str = "\
Usage: cargo xtask <command> [options]

Commands:
  hygiene [--root <dir>]   Fail if forbidden markers or skipped tests are present
  secrets [--root <dir>]   Fail if high-signal credential patterns are present
  policy [--root <dir>]    Fail if capability, CSP, workflow, or fuzz policy drifts
  help                     Show this message
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(io::stderr(), "xtask: {error}");
            ExitCode::from(2)
        }
    }
}

fn dispatch(args: &[String]) -> io::Result<ExitCode> {
    let Some((command, rest)) = args.split_first() else {
        write_stdout(USAGE)?;
        return Ok(ExitCode::from(2));
    };
    match command.as_str() {
        "hygiene" => run_root_scan(rest, ScanKind::Hygiene),
        "secrets" => run_root_scan(rest, ScanKind::Secrets),
        "policy" => run_root_scan(rest, ScanKind::Policy),
        "help" | "--help" | "-h" => {
            write_stdout(USAGE)?;
            Ok(ExitCode::SUCCESS)
        }
        other => {
            let _ = writeln!(io::stderr(), "xtask: unknown command `{other}`");
            write_stdout(USAGE)?;
            Ok(ExitCode::from(2))
        }
    }
}

#[derive(Clone, Copy)]
enum ScanKind {
    Hygiene,
    Secrets,
    Policy,
}

fn run_root_scan(args: &[String], kind: ScanKind) -> io::Result<ExitCode> {
    let Some(root) = parse_root(args) else {
        return Ok(ExitCode::from(2));
    };
    ensure_directory(&root)?;

    let (text, has_findings) = match kind {
        ScanKind::Hygiene => {
            let report = hygiene::check_root(&root)?;
            let has_findings = !report.violations.is_empty();
            (hygiene::format_report(&report), has_findings)
        }
        ScanKind::Secrets => {
            let report = secrets::scan_tree(&root)?;
            let has_findings = !report.findings.is_empty();
            (secrets::format_report(&report), has_findings)
        }
        ScanKind::Policy => {
            let report = policy::check_root(&root)?;
            let has_findings = !report.violations.is_empty();
            (policy::format_report(&report), has_findings)
        }
    };
    write_stdout(&text)?;
    let code = if has_findings {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    };
    Ok(code)
}

/// Parses `--root <dir>`; `None` means a usage error was already printed to
/// stderr and the caller should exit with code 2.
fn parse_root(args: &[String]) -> Option<PathBuf> {
    let mut root = PathBuf::from(".");
    let mut index = 0usize;
    while let Some(argument) = args.get(index) {
        if argument == "--root" {
            let Some(value) = args.get(index.saturating_add(1)) else {
                let _ = writeln!(io::stderr(), "xtask: --root requires a directory");
                return None;
            };
            root = PathBuf::from(value);
            index = index.saturating_add(2);
        } else {
            let _ = writeln!(io::stderr(), "xtask: unexpected argument `{argument}`");
            return None;
        }
    }
    Some(root)
}

fn ensure_directory(root: &std::path::Path) -> io::Result<()> {
    let metadata = std::fs::metadata(root)?;
    if !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a directory", root.display()),
        ));
    }
    Ok(())
}

fn write_stdout(text: &str) -> io::Result<()> {
    io::stdout().lock().write_all(text.as_bytes())
}
