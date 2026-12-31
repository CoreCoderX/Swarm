//! Swarm platform glue for the Tauri shell.
//!
//! On Android this crate registers the native `dev.swarm.platform.PlatformPlugin`
//! (foreground service, storage paths, network status, runtime permissions,
//! launch intent extras and external-intent intake) and exposes typed async
//! methods to the shell crate.
//! On desktop the same methods return real local application-data storage facts
//! and launch configuration from CLI flags, and report
//! [`PlatformError::UnsupportedPlatform`] for Android-only operations.
//!
//! No plugin commands are exposed to JavaScript: the shell crate calls these
//! methods from Rust, so the Tauri capability surface does not grow.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod model;

use std::path::PathBuf;

use async_trait::async_trait;
pub use model::{
    BatteryStatus, DeviceInfo, DynamicColor, DynamicColorScheme, ExternalIntent, ExternalIntents,
    ForegroundRequest, LaunchConfig, MAX_EXTERNAL_INTENT_FILE_BYTES, NetworkStatus,
    NetworkTransport, PermissionState, PermissionStates, SafeAreaInsets, ServiceState, StorageInfo,
};
#[cfg(target_os = "android")]
use serde::{Deserialize, Serialize};
use swarm_domain::Secret;
use swarm_store::{SecretError, SecretKey, SecretStore, validate_secret_value};

#[cfg(target_os = "android")]
use serde::de::DeserializeOwned;
#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime};

/// Identifier of the native plugin registered in `PlatformPlugin.kt`.
#[cfg(target_os = "android")]
const ANDROID_PLUGIN_IDENTIFIER: &str = "dev.swarm.platform";
/// Kotlin class name of the native plugin, resolved by Tauri in that package.
#[cfg(target_os = "android")]
const ANDROID_PLUGIN_CLASS: &str = "PlatformPlugin";

/// Errors returned by platform operations.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    /// The operation only exists on Android and was called on another OS.
    #[error("platform operation `{operation}` is only available on Android")]
    UnsupportedPlatform {
        /// Name of the operation that was requested.
        operation: &'static str,
    },
    /// The native Android plugin rejected the call with a code and message.
    #[error("Android rejected `{command}` ({code}): {message}")]
    Rejected {
        /// Native command name.
        command: &'static str,
        /// Error code supplied by the Kotlin plugin, empty when absent.
        code: String,
        /// Error message supplied by the Kotlin plugin.
        message: String,
    },
    /// The native bridge failed before a response could be decoded.
    #[error("Android plugin call `{command}` failed: {message}")]
    Invoke {
        /// Native command name.
        command: &'static str,
        /// Bridge or decoding failure description.
        message: String,
    },
    /// A desktop application directory could not be resolved.
    #[error("desktop application directory is unavailable: {0}")]
    AppDirectory(String),
}

/// Typed handle to the platform capabilities of the running application.
///
/// One instance is managed by [`init`] on the Tauri application; obtain it from
/// a command with `app.state::<Platform<tauri::Wry>>()`.
pub struct Platform<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _runtime: std::marker::PhantomData<fn() -> R>,
    desktop_data_dir: Option<PathBuf>,
    desktop_cache_dir: Option<PathBuf>,
}

impl<R: Runtime> Clone for Platform<R> {
    fn clone(&self) -> Self {
        Self {
            #[cfg(target_os = "android")]
            handle: self.handle.clone(),
            #[cfg(not(target_os = "android"))]
            _runtime: std::marker::PhantomData,
            desktop_data_dir: self.desktop_data_dir.clone(),
            desktop_cache_dir: self.desktop_cache_dir.clone(),
        }
    }
}

// The async signatures are dictated by the Android JNI round-trip; on desktop
// the same methods resolve synchronously from local application data, hence the
// per-method `unused_async` allowance there.
impl<R: Runtime> Platform<R> {
    /// Whether the current build targets Android.
    pub const fn is_android(&self) -> bool {
        cfg!(target_os = "android")
    }

    /// Registers the platform plugin and manages a [`Platform`] value.
    pub fn init() -> TauriPlugin<R> {
        Builder::new("platform")
            .setup(|app, api| {
                #[cfg(target_os = "android")]
                let handle =
                    api.register_android_plugin(ANDROID_PLUGIN_IDENTIFIER, ANDROID_PLUGIN_CLASS)?;
                #[cfg(not(target_os = "android"))]
                let _ = &api;

                let platform = Platform::<R> {
                    #[cfg(target_os = "android")]
                    handle,
                    #[cfg(not(target_os = "android"))]
                    _runtime: std::marker::PhantomData,
                    desktop_data_dir: app.path().app_data_dir().ok(),
                    desktop_cache_dir: app.path().app_cache_dir().ok(),
                };
                app.manage(platform);
                Ok(())
            })
            .build()
    }

    /// Storage facts for the storage-strategy decision.
    ///
    /// On Android these come from `Context` and `StatFs`; on desktop the shell
    /// reports its local application-data and cache directories with unknown
    /// volume capacities (`None`).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn storage_info(&self) -> Result<StorageInfo, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("getStorageInfo", ()).await
        }
        #[cfg(not(target_os = "android"))]
        {
            let data_dir = self.desktop_data_dir.clone().ok_or_else(|| {
                PlatformError::AppDirectory("the application data directory is unavailable".into())
            })?;
            Ok(StorageInfo {
                platform: "desktop".into(),
                app_specific_external_dir: None,
                internal_files_dir: data_dir.to_string_lossy().into_owned(),
                internal_cache_dir: self
                    .desktop_cache_dir
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
                external_storage_state: "not-applicable".into(),
                external_storage_emulated: None,
                external_files_dirs: Vec::new(),
                internal_available_bytes: None,
                internal_total_bytes: None,
                external_available_bytes: None,
                external_total_bytes: None,
            })
        }
    }

    /// Device identity facts (Android only).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn device_info(&self) -> Result<DeviceInfo, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("getDeviceInfo", ()).await
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(PlatformError::UnsupportedPlatform {
                operation: "device_info",
            })
        }
    }

    /// Launch parameters from the activity intent (Android) or CLI flags (desktop).
    ///
    /// On Android these are read from the intent that started the activity, so
    /// they are a cold-start mechanism: the shell reads them once while
    /// bootstrapping. Warm intents delivered to an existing activity are not
    /// observed by the T0.3 spike.
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn launch_config(&self) -> Result<LaunchConfig, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("getLaunchConfig", ()).await
        }
        #[cfg(not(target_os = "android"))]
        {
            Ok(parse_launch_args(std::env::args()))
        }
    }

    /// Active network transport and metering facts (Android only).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn network_status(&self) -> Result<NetworkStatus, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("getNetworkStatus", ()).await
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(PlatformError::UnsupportedPlatform {
                operation: "network_status",
            })
        }
    }

    /// Current state of the plugin's runtime permission aliases (Android only).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn permission_states(&self) -> Result<PermissionStates, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("checkPermissions", serde_json::json!({})).await
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(PlatformError::UnsupportedPlatform {
                operation: "permission_states",
            })
        }
    }

    /// Shows the system permission prompt for the given aliases (Android only).
    ///
    /// Valid aliases are `postNotification` and `localNetwork`. The resolved
    /// value contains the state of every alias after the prompt completes.
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn request_permissions(
        &self,
        permissions: &[&str],
    ) -> Result<PermissionStates, PlatformError> {
        #[cfg(target_os = "android")]
        {
            #[derive(Serialize)]
            struct Payload<'a> {
                permissions: &'a [&'a str],
            }
            self.call("requestPermissions", Payload { permissions })
                .await
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = permissions;
            Err(PlatformError::UnsupportedPlatform {
                operation: "request_permissions",
            })
        }
    }

    /// Starts the `dataSync` foreground service and its notification (Android only).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn start_foreground(
        &self,
        request: &ForegroundRequest,
    ) -> Result<ServiceState, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("startForeground", request).await
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = request;
            Err(PlatformError::UnsupportedPlatform {
                operation: "start_foreground",
            })
        }
    }

    /// Refreshes the notification title, text and Pause/Resume action (Android only).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn update_foreground(
        &self,
        request: &ForegroundRequest,
    ) -> Result<ServiceState, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("updateForeground", request).await
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = request;
            Err(PlatformError::UnsupportedPlatform {
                operation: "update_foreground",
            })
        }
    }

    /// Stops the foreground service and removes its notification (Android only).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn stop_foreground(&self) -> Result<ServiceState, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("stopForeground", ()).await
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(PlatformError::UnsupportedPlatform {
                operation: "stop_foreground",
            })
        }
    }

    /// Reads the service and notification-action snapshot (Android only).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn service_state(&self) -> Result<ServiceState, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("getServiceState", ()).await
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(PlatformError::UnsupportedPlatform {
                operation: "service_state",
            })
        }
    }

    /// Writes a startup or shell error line to the native Android log
    /// (`logcat`, tag `Swarm`).
    ///
    /// Android release builds have no console attached to the Rust process, so
    /// this is the persistent diagnostic channel for startup failures. The
    /// message is truncated before it crosses the bridge; callers pass only
    /// stable codes and tokens, never secrets or file contents.
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn log_error(&self, message: &str) -> Result<(), PlatformError> {
        #[cfg(target_os = "android")]
        {
            #[derive(Serialize)]
            struct Payload<'a> {
                message: &'a str,
            }
            #[derive(Deserialize)]
            struct Ack {}
            let clipped: String = message.chars().take(2000).collect();
            let _: Ack = self.call("logError", Payload { message: &clipped }).await?;
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = message;
            Err(PlatformError::UnsupportedPlatform {
                operation: "log_error",
            })
        }
    }

    /// Edge insets reserved by the system bars and display cutout, in CSS
    /// pixels.
    ///
    /// Android reads the root window insets (`systemBars() | displayCutout()`)
    /// and converts them from pixels to `dp`. Desktop returns zeros so the UI
    /// can call the same command on every platform.
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn safe_area_insets(&self) -> Result<SafeAreaInsets, PlatformError> {
        #[cfg(target_os = "android")]
        {
            let insets: SafeAreaInsets = self.call("getSafeAreaInsets", ()).await?;
            Ok(insets.sanitized())
        }
        #[cfg(not(target_os = "android"))]
        {
            Ok(SafeAreaInsets::default())
        }
    }

    /// Android Material You system dynamic-color roles (Android 14+).
    ///
    /// Returns complete light and dark palettes when the platform reports
    /// valid `#rrggbb` role values; older Android releases, malformed bridge
    /// payloads, and non-Android targets return an unavailable payload so the
    /// UI keeps the seed palette.
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn dynamic_color(&self) -> Result<DynamicColor, PlatformError> {
        #[cfg(target_os = "android")]
        {
            let color: DynamicColor = self.call("getDynamicColor", ()).await?;
            Ok(color.sanitized())
        }
        #[cfg(not(target_os = "android"))]
        {
            Ok(DynamicColor::default())
        }
    }

    /// Battery level, charging state, and battery-saver state (Android only).
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn battery_status(&self) -> Result<BatteryStatus, PlatformError> {
        #[cfg(target_os = "android")]
        {
            self.call("getBatteryStatus", ()).await
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(PlatformError::UnsupportedPlatform {
                operation: "battery_status",
            })
        }
    }

    /// Drains external sources delivered through Android intents (Android only).
    ///
    /// Returns ready `magnet:` links, shared magnet text and shared `.torrent`
    /// files, oldest first. File payloads stay Base64-encoded until the shell
    /// calls [`ExternalIntent::decode_file_base64`], which enforces the size
    /// limit. The native side may still be reading a just-shared file on its
    /// background thread, so callers drain periodically.
    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    pub async fn take_external_intents(&self) -> Result<Vec<ExternalIntent>, PlatformError> {
        #[cfg(target_os = "android")]
        {
            let batch: ExternalIntents = self.call("takeExternalIntents", ()).await?;
            Ok(batch.intents)
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(PlatformError::UnsupportedPlatform {
                operation: "take_external_intents",
            })
        }
    }

    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    async fn secret_get(&self, key: &str) -> Result<Option<String>, PlatformError> {
        #[cfg(target_os = "android")]
        {
            #[derive(Serialize)]
            struct Payload<'a> {
                key: &'a str,
            }
            #[derive(Deserialize)]
            struct Response {
                #[serde(default)]
                value: Option<String>,
            }
            let response: Response = self.call("getSecret", Payload { key }).await?;
            Ok(response.value)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = key;
            Err(PlatformError::UnsupportedPlatform {
                operation: "secret_get",
            })
        }
    }

    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    async fn secret_set(&self, key: &str, value: &str) -> Result<(), PlatformError> {
        #[cfg(target_os = "android")]
        {
            #[derive(Serialize)]
            struct Payload<'a> {
                key: &'a str,
                value: &'a str,
            }
            #[derive(Deserialize)]
            struct Ack {}
            let _: Ack = self.call("setSecret", Payload { key, value }).await?;
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (key, value);
            Err(PlatformError::UnsupportedPlatform {
                operation: "secret_set",
            })
        }
    }

    #[cfg_attr(
        not(target_os = "android"),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    async fn secret_delete(&self, key: &str) -> Result<(), PlatformError> {
        #[cfg(target_os = "android")]
        {
            #[derive(Serialize)]
            struct Payload<'a> {
                key: &'a str,
            }
            #[derive(Deserialize)]
            struct Ack {}
            let _: Ack = self.call("deleteSecret", Payload { key }).await?;
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = key;
            Err(PlatformError::UnsupportedPlatform {
                operation: "secret_delete",
            })
        }
    }

    #[cfg(target_os = "android")]
    async fn call<T: DeserializeOwned>(
        &self,
        command: &'static str,
        payload: impl Serialize,
    ) -> Result<T, PlatformError> {
        self.handle
            .run_mobile_plugin_async::<T>(command, payload)
            .await
            .map_err(|error| map_invoke_error(command, error))
    }
}

/// `SecretStore` backed by the Android Keystore through the native platform
/// plugin.
///
/// Secrets are AES-256-GCM encrypted on device with a non-exportable Keystore
/// key and never touch SQLite, preferences in plaintext, or logs. On non-Android
/// targets every operation fails closed with [`SecretError::Unavailable`].
pub struct AndroidSecretStore<R: Runtime> {
    platform: Platform<R>,
}

impl<R: Runtime> AndroidSecretStore<R> {
    /// Wraps a platform handle.
    #[must_use]
    pub fn new(platform: Platform<R>) -> Self {
        Self { platform }
    }
}

impl<R: Runtime> std::fmt::Debug for AndroidSecretStore<R> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("AndroidSecretStore")
    }
}

/// Maps a platform plugin failure to a stable [`SecretError`] without
/// retaining native error text or secret material.
fn map_secret_error(operation: &'static str, error: PlatformError) -> SecretError {
    match error {
        PlatformError::Rejected { code, .. } => match code.as_str() {
            "INVALID_KEY" | "INVALID_VALUE" => SecretError::InvalidValue { rule: "rejected" },
            "SECRET_CORRUPT" => SecretError::CorruptEntry { operation },
            _ => SecretError::Unavailable { operation },
        },
        PlatformError::UnsupportedPlatform { .. }
        | PlatformError::Invoke { .. }
        | PlatformError::AppDirectory(_) => SecretError::Unavailable { operation },
    }
}

/// Validates a value returned from the Keystore, treating malformed entries as
/// corruption instead of returning them to callers.
fn validate_loaded_secret(
    operation: &'static str,
    value: String,
) -> Result<Secret<String>, SecretError> {
    let secret = Secret::new(value);
    match validate_secret_value(&secret) {
        Ok(()) => Ok(secret),
        Err(_) => Err(SecretError::CorruptEntry { operation }),
    }
}

#[async_trait]
impl<R: Runtime> SecretStore for AndroidSecretStore<R> {
    async fn store(&self, key: &SecretKey, value: &Secret<String>) -> Result<(), SecretError> {
        validate_secret_value(value)?;
        self.platform
            .secret_set(key.as_str(), value.expose_secret())
            .await
            .map_err(|error| map_secret_error("store", error))
    }

    async fn load(&self, key: &SecretKey) -> Result<Option<Secret<String>>, SecretError> {
        match self
            .platform
            .secret_get(key.as_str())
            .await
            .map_err(|error| map_secret_error("load", error))?
        {
            Some(value) => validate_loaded_secret("load", value).map(Some),
            None => Ok(None),
        }
    }

    async fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
        self.platform
            .secret_delete(key.as_str())
            .await
            .map_err(|error| map_secret_error("delete", error))
    }
}

#[cfg(target_os = "android")]
fn map_invoke_error(
    command: &'static str,
    error: tauri::plugin::mobile::PluginInvokeError,
) -> PlatformError {
    match error {
        tauri::plugin::mobile::PluginInvokeError::InvokeRejected(rejection) => {
            PlatformError::Rejected {
                command,
                code: rejection.code.unwrap_or_default(),
                message: rejection.message.unwrap_or_default(),
            }
        }
        other => PlatformError::Invoke {
            command,
            message: other.to_string(),
        },
    }
}

/// Parses the desktop hello-torrent CLI flags into a [`LaunchConfig`].
///
/// Recognised flags: `--hello-url <url>`, `--hello-auto-start`,
/// `--hello-rate-limit-bps <n>` and `--hello-wifi-only`. Unknown arguments and
/// malformed numbers are ignored; the first argument (the program path) is skipped.
pub fn parse_launch_args<I>(args: I) -> LaunchConfig
where
    I: IntoIterator<Item = String>,
{
    let mut config = LaunchConfig::default();
    let mut iter = args.into_iter().skip(1);
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--hello-url" => {
                if let Some(value) = iter.next() {
                    config.url = value;
                    config.has_extras = true;
                }
            }
            "--hello-auto-start" => {
                config.auto_start = true;
                config.has_extras = true;
            }
            "--hello-rate-limit-bps" => {
                if let Some(Ok(value)) = iter.next().map(|raw| raw.parse::<u64>()) {
                    config.rate_limit_bps = value;
                    config.has_extras = true;
                }
            }
            "--hello-wifi-only" => {
                config.wifi_only = true;
                config.has_extras = true;
            }
            _ => {}
        }
    }
    if config.has_extras {
        config.action = "desktop-cli".into();
    }
    config
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use swarm_store::SecretError;

    use super::{
        LaunchConfig, PlatformError, map_secret_error, parse_launch_args, validate_loaded_secret,
    };
    use crate::model::{MAX_SAFE_AREA_INSET, SafeAreaInsets};

    #[test]
    fn safe_area_insets_clamp_invalid_values_and_keep_valid_edges() {
        let valid = SafeAreaInsets {
            top: 24.0,
            right: 0.5,
            bottom: 48.0,
            left: 12.0,
        };
        assert_eq!(valid.sanitized(), valid);
        let malformed = SafeAreaInsets {
            top: -8.0,
            right: f64::NAN,
            bottom: f64::INFINITY,
            left: MAX_SAFE_AREA_INSET + 25.0,
        };
        assert_eq!(
            malformed.sanitized(),
            SafeAreaInsets {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: MAX_SAFE_AREA_INSET,
            }
        );
    }

    #[test]
    fn safe_area_insets_deserialize_missing_edges_as_zero() {
        let parsed: SafeAreaInsets = serde_json::from_value(serde_json::json!({ "top": 24.0 }))
            .expect("partial inset payload should deserialize");
        assert_eq!(
            parsed,
            SafeAreaInsets {
                top: 24.0,
                ..SafeAreaInsets::default()
            }
        );
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn secret_errors_map_to_stable_categories_without_native_text() {
        let rejected = |code: &str| PlatformError::Rejected {
            command: "getSecret",
            code: code.to_owned(),
            message: "CANARY-SECRET-MARKER".to_owned(),
        };
        let invalid = map_secret_error("load", rejected("INVALID_VALUE"));
        assert_eq!(invalid, SecretError::InvalidValue { rule: "rejected" });
        assert_eq!(
            map_secret_error("load", rejected("INVALID_KEY")),
            SecretError::InvalidValue { rule: "rejected" }
        );
        assert_eq!(
            map_secret_error("load", rejected("SECRET_CORRUPT")),
            SecretError::CorruptEntry { operation: "load" }
        );
        assert_eq!(
            map_secret_error("store", rejected("SECRET_IO")),
            SecretError::Unavailable { operation: "store" }
        );
        assert_eq!(
            map_secret_error("delete", rejected("SECRET_UNAVAILABLE")),
            SecretError::Unavailable {
                operation: "delete"
            }
        );
        assert_eq!(
            map_secret_error("load", rejected("UNKNOWN")),
            SecretError::Unavailable { operation: "load" }
        );
        let unsupported = map_secret_error(
            "store",
            PlatformError::UnsupportedPlatform {
                operation: "secret_set",
            },
        );
        assert_eq!(unsupported, SecretError::Unavailable { operation: "store" });
        let invoke = map_secret_error(
            "load",
            PlatformError::Invoke {
                command: "getSecret",
                message: "CANARY-SECRET-MARKER".to_owned(),
            },
        );
        assert_eq!(invoke, SecretError::Unavailable { operation: "load" });
        for error in [invalid, invoke] {
            let rendered = format!("{error} {error:?}");
            assert!(!rendered.contains("CANARY-SECRET-MARKER"));
        }
    }

    #[test]
    fn loaded_secrets_are_revalidated_as_corrupt_when_malformed() {
        assert!(validate_loaded_secret("load", "api-key".to_owned()).is_ok());
        assert_eq!(
            validate_loaded_secret("load", String::new()),
            Err(SecretError::CorruptEntry { operation: "load" })
        );
        assert_eq!(
            validate_loaded_secret("load", "CANARY\0MARKER".to_owned()),
            Err(SecretError::CorruptEntry { operation: "load" })
        );
        let oversized = "a".repeat(swarm_store::MAX_SECRET_BYTES + 1);
        assert_eq!(
            validate_loaded_secret("load", oversized),
            Err(SecretError::CorruptEntry { operation: "load" })
        );
    }

    #[test]
    fn empty_secret_ack_deserializes_from_empty_object() {
        #[derive(Deserialize)]
        struct Ack {}
        let parsed: Ack = serde_json::from_value(serde_json::json!({}))
            .expect("empty plugin acknowledgement should deserialize");
        let _ = parsed;
    }

    #[test]
    fn parses_every_hello_flag() {
        let parsed = parse_launch_args(args(&[
            "swarm",
            "--hello-url",
            "http://127.0.0.1:8080/hello.torrent",
            "--hello-auto-start",
            "--hello-rate-limit-bps",
            "524288",
            "--hello-wifi-only",
        ]));
        assert_eq!(
            parsed,
            LaunchConfig {
                action: "desktop-cli".into(),
                has_extras: true,
                url: "http://127.0.0.1:8080/hello.torrent".into(),
                auto_start: true,
                rate_limit_bps: 524_288,
                wifi_only: true,
            }
        );
    }

    #[test]
    fn returns_defaults_without_hello_flags() {
        assert_eq!(
            parse_launch_args(args(&["swarm", "--unrelated"])),
            LaunchConfig::default()
        );
    }

    #[test]
    fn ignores_malformed_numbers_and_missing_values() {
        let parsed = parse_launch_args(args(&[
            "swarm",
            "--hello-rate-limit-bps",
            "not-a-number",
            "--hello-url",
        ]));
        assert!(!parsed.has_extras);
        assert_eq!(parsed.rate_limit_bps, 0);
        assert_eq!(parsed.url, "");
    }
}
