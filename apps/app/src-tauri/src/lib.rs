//! Thin Tauri 2 shell for Swarm.
//!
//! This crate only wires plugins, capabilities, and command forwarding to the
//! core crates. Business logic never lives here (`AGENT.md` §2.2). The
//! throwaway T0.3 `hello` spike was removed in Phase 1; the headless engine
//! lives in `crates/swarm-engine` and desktop wiring arrives in Phase 3.
//! Command and event types come from `swarm-ipc` and are exported to
//! TypeScript through `ipc` (ADR-0007).

#![forbid(unsafe_code)]

pub mod ipc;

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
    tauri::Builder::default()
        .plugin(Platform::init())
        .invoke_handler(ipc.invoke_handler())
        .run(tauri::generate_context!())
}
