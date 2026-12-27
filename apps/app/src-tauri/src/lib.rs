//! Thin Tauri 2 shell for Swarm.
//!
//! This crate only wires plugins, capabilities, and command forwarding to the
//! core crates. Business logic never lives here (`AGENT.md` §2.2).

#![forbid(unsafe_code)]

/// Runs the Tauri application event loop.
///
/// # Errors
///
/// Returns a Tauri error if the runtime cannot start or the webview fails to
/// initialize.
pub fn run() -> tauri::Result<()> {
    tauri::Builder::default().run(tauri::generate_context!())
}
