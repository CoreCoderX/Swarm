//! Tauri plugin build script.
//!
//! Registers the Android library project with the Tauri CLI so Gradle includes
//! `:tauri-plugin-platform-android`, and adds the external-source intent
//! filters the native plugin listens for (`magnet:` links opened with `VIEW`
//! and magnet text shared with `SEND`). `.torrent` file associations come from
//! the application's `bundle.fileAssociations` configuration, which Tauri
//! injects into the same activity.

use std::io::{self, Write as _};

/// `<activity>` children inserted into the generated Android manifest.
///
/// The Tauri CLI writes the manifest only for Android builds; on other targets
/// the manifest update is a no-op.
const EXTERNAL_INTENT_FILTERS: &str = r#"<intent-filter>
    <action android:name="android.intent.action.VIEW" />
    <category android:name="android.intent.category.DEFAULT" />
    <category android:name="android.intent.category.BROWSABLE" />
    <data android:scheme="magnet" />
</intent-filter>
<intent-filter>
    <action android:name="android.intent.action.SEND" />
    <category android:name="android.intent.category.DEFAULT" />
    <data android:mimeType="text/plain" />
</intent-filter>"#;

fn main() {
    tauri_plugin::Builder::new(&[])
        .android_path("android")
        .build();

    if let Err(error) = tauri_plugin::mobile::update_android_manifest(
        "SWARM EXTERNAL INTENTS",
        "activity",
        EXTERNAL_INTENT_FILTERS.to_owned(),
    ) {
        // Report without failing the build: desktop builds have no Android
        // manifest, and a failed injection only disables intent delivery.
        let _ = writeln!(
            io::stdout(),
            "cargo:warning=Swarm could not add external-intent filters to the Android manifest: {error}"
        );
    }
}
