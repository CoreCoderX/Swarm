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
pub mod mobile;
pub mod state;
pub mod update;

#[cfg(not(target_os = "android"))]
use std::path::PathBuf;
#[cfg(any(target_os = "android", target_os = "windows"))]
use std::sync::Arc;

use tauri::Manager;
use tauri_plugin_platform_android::Platform;
use tauri_plugin_player_android::Player;
#[cfg(target_os = "windows")]
use tauri_plugin_player_windows::{MainThreadDispatch, WindowsPlayer};

use crate::state::AppState;

/// Spawns a task on the current Tokio runtime, or on Tauri's global runtime
/// when called from a synchronous context such as app setup.
pub(crate) fn spawn_task<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(future)
    } else {
        tauri::async_runtime::handle().inner().spawn(future)
    }
}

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
///
/// Android resolves its workspace through the platform plugin inside the
/// deferred bootstrap, so it never calls this synchronous path lookup while the
/// main thread is still inside Tauri's setup callback.
#[cfg(not(target_os = "android"))]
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

fn build_app() -> tauri::Result<tauri::App<tauri::Wry>> {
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
    builder
        .setup(|app| {
            #[cfg(target_os = "android")]
            {
                // Platform plugin commands are dispatched to the Android main
                // thread, which is still draining this setup callback. Publish
                // a pending state and let the deferred bootstrap resolve the
                // workspace and start the core once setup returns.
                let platform = app.state::<Platform<tauri::Wry>>().inner().clone();
                let player = Arc::clone(&app.state::<Arc<Player<tauri::Wry>>>());
                let state = AppState::pending();
                state.start_deferred_android(platform, player);
                app.manage(state);
            }
            #[cfg(not(target_os = "android"))]
            {
                let data_dir = resolve_data_dir(app);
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
                    not(target_os = "windows"),
                    any(target_os = "macos", target_os = "linux")
                ))]
                let state = {
                    let updater = desktop::updater::desktop_backend(app.handle());
                    tauri::async_runtime::block_on(AppState::start_with_updater(&data_dir, updater))
                };
                #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
                let state = tauri::async_runtime::block_on(AppState::start(&data_dir));
                let state =
                    state.map_err(|error| format!("core startup failed: {}", error.code))?;
                app.manage(state);
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                {
                    let handle = app.handle().clone();
                    let state = app.state::<AppState>();
                    let inner = state
                        .ready_inner()
                        .ok_or("application state not ready after startup")?;
                    inner
                        .desktop()
                        .install_seams(desktop::platform::os_seams(&handle));
                    tauri::async_runtime::block_on(inner.desktop().sync_autostart());
                    let args: Vec<String> = std::env::args_os()
                        .skip(1)
                        .map(|arg| arg.to_string_lossy().into_owned())
                        .collect();
                    inner.desktop().ingest_external_args(&args);
                    desktop::platform::register_deep_links(&handle);
                }
            }
            Ok(())
        })
        .invoke_handler(ipc.invoke_handler())
        .build(tauri::generate_context!())
}

fn on_run_event(handle: &tauri::AppHandle<tauri::Wry>, event: &tauri::RunEvent) {
    match event {
        tauri::RunEvent::Exit => {
            if let Some(state) = handle.try_state::<AppState>() {
                tauri::async_runtime::block_on(state.shutdown());
            }
        }
        #[cfg(target_os = "android")]
        tauri::RunEvent::Resumed => {
            if let Some(state) = handle.try_state::<AppState>()
                && let Some(inner) = state.ready_inner()
                && let Some(mobile) = inner.mobile()
            {
                mobile.notify_resumed();
            }
        }
        _ => {}
    }
}

/// Runs the Tauri application event loop, starting the core under the app
/// data folder and shutting it down gracefully on exit.
///
/// # Errors
///
/// Returns a Tauri error if the runtime cannot start, the core fails to start,
/// or the webview fails to initialize.
#[cfg(not(target_os = "android"))]
pub fn run() -> tauri::Result<()> {
    let app = build_app()?;
    app.run(|handle, event| on_run_event(handle, &event));
    Ok(())
}

/// Android entry point generated by Tauri's mobile bindings.
///
/// The app starts its core from a deferred bootstrap, so this only builds the
/// event loop and fails with a diagnostic line when that is impossible.
#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn run() {
    match build_app() {
        Ok(app) => app.run(|handle, event| on_run_event(handle, &event)),
        Err(error) => {
            let message = format!("Swarm failed to start: {error}\n");
            if std::io::Write::write_all(&mut std::io::stderr().lock(), message.as_bytes()).is_err()
            {
                std::process::exit(1);
            }
        }
    }
}
