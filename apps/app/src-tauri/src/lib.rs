//! Thin Tauri 2 shell for Swarm.
//!
//! This crate only wires plugins, capabilities, and command forwarding to the
//! core crates. Business logic never lives here (`AGENTS.md` A2.2). Command and
//! event types come from `swarm-ipc` and are exported to TypeScript through
//! `ipc` (ADR-0007).

#![forbid(unsafe_code)]

pub mod ipc;
pub mod state;

use std::path::PathBuf;
#[cfg(target_os = "android")]
use std::sync::Arc;

use tauri::Manager;
use tauri_plugin_platform_android::Platform;
use tauri_plugin_player_android::Player;

use crate::state::AppState;

/// Resolves the data folder: `SWARM_DATA_DIR` when set (isolated verification
/// and tests), otherwise the platform app-data folder for this app.
fn resolve_data_dir(app: &tauri::App) -> PathBuf {
    if let Some(override_dir) = std::env::var_os("SWARM_DATA_DIR")
        && !override_dir.is_empty()
    {
        return PathBuf::from(override_dir);
    }
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("swarm"))
}

/// Runs the Tauri application event loop, starting the core under the app
/// data folder and shutting it down gracefully on exit.
///
/// # Errors
///
/// Returns a Tauri error if the runtime cannot start, the core fails to start,
/// or the webview fails to initialize.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> tauri::Result<()> {
    let ipc = ipc::builder::<tauri::Wry>();
    let app = tauri::Builder::default()
        .plugin(Platform::init())
        .plugin(Player::init())
        .setup(|app| {
            let data_dir = resolve_data_dir(app);
            #[cfg(target_os = "android")]
            let state = {
                let player = Arc::clone(&app.state::<Arc<Player<tauri::Wry>>>());
                tauri::async_runtime::block_on(AppState::start_with_player(&data_dir, Some(player)))
            };
            #[cfg(not(target_os = "android"))]
            let state = tauri::async_runtime::block_on(AppState::start(&data_dir));
            let state = state.map_err(|error| format!("core startup failed: {}", error.code))?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(ipc.invoke_handler())
        .build(tauri::generate_context!())?;
    app.run(|handle, event| {
        if matches!(event, tauri::RunEvent::Exit)
            && let Some(state) = handle.try_state::<AppState>()
        {
            let _ = tauri::async_runtime::block_on(state.core().shutdown());
        }
    });
    Ok(())
}
