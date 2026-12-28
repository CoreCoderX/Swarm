//! Writes or checks the generated TypeScript IPC bindings.
//!
//! Run through `just bindings` (`--write`) or `just bindings-check`
//! (`--check`). The binary never prints to stdout so the recipes stay clean;
//! the only output is an error on stderr when a check fails.

use std::io::{self, Write as _};
use std::process::ExitCode;

use swarm_app_lib::ipc;

const USAGE: &str = "Usage: export_bindings <--write|--check>";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(io::stderr(), "export_bindings: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--write" => {
            ipc::export_bindings(&ipc::bindings_path()).map_err(|error| error.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        [flag] if flag == "--check" => match ipc::check_bindings() {
            Ok(()) => Ok(ExitCode::SUCCESS),
            Err(message) => {
                let _ = writeln!(io::stderr(), "export_bindings: {message}");
                Ok(ExitCode::from(1))
            }
        },
        _ => {
            let _ = writeln!(io::stderr(), "{USAGE}");
            Ok(ExitCode::from(2))
        }
    }
}
