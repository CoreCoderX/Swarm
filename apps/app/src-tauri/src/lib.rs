//! Thin Tauri 2 shell for Swarm.
//!
//! This crate only wires plugins, capabilities, and command forwarding to the
//! core crates. Business logic never lives here (`AGENT.md` §2.2). The `hello`
//! module is the throwaway T0.3 spike documented in ADR-0003 and is replaced by
//! `crates/swarm-engine` in Phases 1–2. Command and event types come from
//! `swarm-ipc` and are exported to TypeScript through `ipc` (ADR-0007).

#![forbid(unsafe_code)]

mod hello;
pub mod ipc;

use std::sync::Arc;

use tauri::Manager as _;
use tauri_plugin_platform_android::Platform;

/// Runs the Tauri application event loop.
///
/// # Errors
///
/// Returns a Tauri error if the runtime cannot start or the webview fails to
/// initialize.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> tauri::Result<()> {
    let ipc = ipc::builder::<tauri::Wry>();
    let app = tauri::Builder::default()
        .plugin(Platform::init())
        .setup(|app| {
            let platform = app.state::<Platform<tauri::Wry>>().inner().clone();
            let hello = Arc::new(hello::HelloState::new(Arc::new(platform)));
            app.manage(Arc::clone(&hello));
            let bootstrap = tauri::async_runtime::spawn({
                let hello = Arc::clone(&hello);
                async move { hello.bootstrap().await }
            });
            let poller = tauri::async_runtime::spawn(async move { hello.poll_loop().await });
            app.state::<Arc<hello::HelloState>>()
                .register_tasks(vec![bootstrap, poller]);
            Ok(())
        })
        .invoke_handler(ipc.invoke_handler())
        .build(tauri::generate_context!())?;
    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event
            && let Some(state) = app_handle.try_state::<Arc<hello::HelloState>>()
        {
            state.shutdown();
        }
    });
    Ok(())
}
