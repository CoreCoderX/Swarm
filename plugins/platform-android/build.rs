//! Tauri plugin build script.
//!
//! Registers the Android library project with the Tauri CLI so Gradle includes
//! `:tauri-plugin-platform-android` in the generated application project. No
//! plugin commands are exposed to JavaScript: the shell crate calls the native
//! plugin from Rust only, so the command list stays empty and no generated
//! permission files are required.

fn main() {
    tauri_plugin::Builder::new(&[])
        .android_path("android")
        .build();
}
