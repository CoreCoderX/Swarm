//! Binary entry point for the Swarm Tauri shell.

// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> tauri::Result<()> {
    swarm_app_lib::run()
}
