//! Tauri Specta wiring, the sample IPC command, and binding export helpers.
//!
//! `builder()` is the single list of commands exposed to the UI. The runtime
//! registers its `invoke_handler()` and `export_bindings()` renders the same
//! builder to TypeScript, so the committed bindings cannot describe a
//! different command set than the shell serves.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use specta_typescript::Typescript;
use swarm_ipc::{
    AppError, EventEnvelope, IPC_PROTOCOL_VERSION, SampleRequest, SampleResponse,
    SampleStreamEvent, sample_roundtrip,
};
use tauri::Runtime;
use tauri::ipc::Channel;
use tauri_specta::{Builder, collect_commands};

use crate::hello;

/// Committed TypeScript bindings, resolved from the crate root so the path is
/// independent of the working directory the generator runs in.
#[must_use]
pub fn bindings_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/lib/ipc/bindings.ts")
}

/// Builds the Specta builder describing every Swarm command and shared type.
///
/// Generic over the Tauri runtime so integration tests can exercise the same
/// command list on `tauri::test::MockRuntime` while the app uses `tauri::Wry`.
#[must_use]
pub fn builder<R: Runtime>() -> Builder<R> {
    Builder::<R>::new()
        .commands(collect_commands![
            hello::hello_get_status,
            hello::hello_start,
            hello::hello_pause,
            hello::hello_resume,
            hello::hello_stop,
            hello::hello_set_wifi_only,
            hello::hello_refresh,
            hello::hello_get_launch_config,
            hello::hello_storage_info,
            hello::hello_network_status,
            hello::hello_permission_states,
            hello::hello_request_notifications,
            hello::hello_request_local_network,
            ipc_sample_roundtrip,
        ])
        // `AppError` is the error arm of every `Result`, and the default
        // `Throw` error mode does not render error types on its own. Exporting
        // it explicitly gives the UI a typed error envelope.
        .typ::<AppError>()
        .constant("IPC_PROTOCOL_VERSION", IPC_PROTOCOL_VERSION)
}

/// Writes the generated TypeScript bindings to `path`.
///
/// # Errors
///
/// Returns the Specta export error when command/type metadata cannot be
/// rendered or the file cannot be written.
pub fn export_bindings(path: &Path) -> Result<(), specta_typescript::Error> {
    builder::<tauri::Wry>().export(Typescript::default(), path)
}

/// Fails when the committed bindings differ from freshly generated output.
///
/// Generation goes to a unique file in the OS temporary directory and is
/// removed before returning, so a check never modifies the repository.
///
/// # Errors
///
/// Returns a human-readable explanation when the bindings are missing, stale,
/// or cannot be generated.
pub fn check_bindings() -> Result<(), String> {
    let target = bindings_path();
    let temp = std::env::temp_dir().join(format!("swarm-ipc-bindings-{}.ts", std::process::id()));
    let export_result = export_bindings(&temp);
    if let Err(error) = export_result {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("cannot generate IPC bindings: {error}"));
    }
    let generated = std::fs::read(&temp);
    let _ = std::fs::remove_file(&temp);
    let generated = generated.map_err(|error| {
        format!(
            "cannot read generated IPC bindings at {}: {error}",
            temp.display()
        )
    })?;
    let committed = match std::fs::read(&target) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "{} is missing; run `just bindings` and commit the result",
                target.display()
            ));
        }
        Err(error) => {
            return Err(format!(
                "cannot read committed IPC bindings at {}: {error}",
                target.display()
            ));
        }
    };
    if committed != generated {
        return Err(format!(
            "{} is stale; run `just bindings` and commit the result",
            target.display()
        ));
    }
    Ok(())
}

/// Validates a sample request, streams a snapshot and a delta on `on_event`,
/// and returns the projected response.
///
/// Diagnostic command that proves the typed command, error envelope, and
/// channel event envelope round-trip end to end.
///
/// # Errors
///
/// Returns `invalid_request` when `request` fails validation, or `internal`
/// when an envelope cannot be delivered on `on_event`.
// Tauri command arguments are owned because the macro deserializes them from
// the invoke body, and `Channel` is only accepted by value.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn ipc_sample_roundtrip(
    request: SampleRequest,
    on_event: Channel<EventEnvelope<SampleStreamEvent>>,
) -> Result<SampleResponse, AppError> {
    let (response, envelopes) = sample_roundtrip(&request, current_time_ms())?;
    for envelope in envelopes {
        on_event
            .send(envelope)
            .map_err(|_| AppError::internal("channel_send"))?;
    }
    Ok(response)
}

fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}
