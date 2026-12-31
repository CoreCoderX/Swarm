//! Thin Tauri 2 shell for Swarm.
//!
//! This crate only wires plugins, capabilities, and command forwarding to the
//! core crates. Business logic never lives here (`AGENTS.md` A2.2). Command and
//! event types come from `swarm-ipc` and are exported to TypeScript through
//! `ipc` (ADR-0007).

#![forbid(unsafe_code)]

mod core_stream;
pub mod desktop;
pub mod ipc;
pub mod state;
pub mod update;

use std::path::PathBuf;
#[cfg(any(target_os = "android", target_os = "windows"))]
use std::sync::Arc;

use tauri::Manager;
use tauri_plugin_platform_android::Platform;
use tauri_plugin_player_android::Player;
#[cfg(target_os = "windows")]
use tauri_plugin_player_windows::{MainThreadDispatch, WindowsPlayer};

use crate::state::AppState;

/// Builds the Windows libmpv backend when `libmpv-2.dll` can be loaded.
///
/// `None` when the runtime DLL is missing or incompatible (or the main window
/// handle is unavailable); the core then keeps Tier 1 `<video>` playback.
#[cfg(target_os = "windows")]
fn windows_player(app: &tauri::App) -> Option<Arc<WindowsPlayer>> {
    let handle = app.handle().clone();
    let dispatch: MainThreadDispatch =
        Arc::new(move |task| handle.run_on_main_thread(task).is_ok());
    let main_hwnd = app
        .get_webview_window("main")
        .and_then(|window| window.hwnd().ok())
        .map_or(0, |hwnd| hwnd.0 as isize);
    WindowsPlayer::try_available(main_hwnd, dispatch)
}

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
    let builder = tauri::Builder::default()
        .plugin(Platform::init())
        .plugin(Player::init());
    // Single-instance must initialize before the other desktop plugins so a
    // second launch forwards its arguments and exits immediately.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let builder = builder
        .plugin(desktop::platform::single_instance_plugin())
        .plugin(desktop::platform::autostart_plugin())
        .plugin(desktop::platform::notification_plugin())
        .plugin(desktop::platform::window_state_plugin())
        .plugin(desktop::platform::deep_link_plugin())
        .plugin(desktop::updater::plugin());
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let builder = builder.on_window_event(desktop::platform::on_window_event);
    let app = builder
        .setup(|app| {
            let data_dir = resolve_data_dir(app);
            #[cfg(target_os = "android")]
            let state = {
                let player = Arc::clone(&app.state::<Arc<Player<tauri::Wry>>>());
                tauri::async_runtime::block_on(AppState::start_with_player(&data_dir, Some(player)))
            };
            #[cfg(target_os = "windows")]
            let state = {
                let windows_player = windows_player(app);
                let updater = desktop::updater::desktop_backend(app.handle());
                tauri::async_runtime::block_on(AppState::start_with_windows_player(
                    &data_dir,
                    windows_player,
                    updater,
                ))
            };
            #[cfg(all(
                not(target_os = "android"),
                not(target_os = "windows"),
                any(target_os = "macos", target_os = "linux")
            ))]
            let state = {
                let updater = desktop::updater::desktop_backend(app.handle());
                tauri::async_runtime::block_on(AppState::start_with_updater(&data_dir, updater))
            };
            #[cfg(not(any(
                target_os = "android",
                target_os = "windows",
                target_os = "macos",
                target_os = "linux"
            )))]
            let state = tauri::async_runtime::block_on(AppState::start(&data_dir));
            let state = state.map_err(|error| format!("core startup failed: {}", error.code))?;
            app.manage(state);
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            {
                let handle = app.handle().clone();
                let state = app.state::<AppState>();
                state
                    .desktop()
                    .install_seams(desktop::platform::os_seams(&handle));
                tauri::async_runtime::block_on(state.desktop().sync_autostart());
                let args: Vec<String> = std::env::args_os()
                    .skip(1)
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect();
                state.desktop().ingest_external_args(&args);
                desktop::platform::register_deep_links(&handle);
            }
            Ok(())
        })
        .invoke_handler(ipc.invoke_handler())
        .build(tauri::generate_context!())?;
    app.run(|handle, event| {
        if matches!(event, tauri::RunEvent::Exit)
            && let Some(state) = handle.try_state::<AppState>()
        {
            tauri::async_runtime::block_on(state.shutdown());
        }
    });
    Ok(())
}
