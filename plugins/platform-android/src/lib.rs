//! Swarm platform glue for the Tauri shell.
//!
//! On Android this crate registers the native `dev.swarm.platform.PlatformPlugin`
//! (foreground service, storage paths, network status, runtime permissions and
//! launch intent extras) and exposes typed async methods to the shell crate.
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

pub use model::{
    DeviceInfo, ForegroundRequest, LaunchConfig, NetworkStatus, NetworkTransport, PermissionState,
    PermissionStates, ServiceState, StorageInfo,
};

#[cfg(target_os = "android")]
use serde::{Serialize, de::DeserializeOwned};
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
    use super::{LaunchConfig, parse_launch_args};

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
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
