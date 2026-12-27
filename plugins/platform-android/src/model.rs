//! Serializable data exchanged between the Rust shell and the native platform plugin.

use serde::{Deserialize, Deserializer, Serialize};

/// Storage facts reported by the platform for the T0.3 storage-strategy spike.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct StorageInfo {
    /// Operating system family: `android` or `desktop`.
    pub platform: String,
    /// App-specific external files directory (`Context.getExternalFilesDir(null)`).
    pub app_specific_external_dir: Option<String>,
    /// App-private internal files directory (`Context.getFilesDir()`).
    pub internal_files_dir: String,
    /// App-private internal cache directory (`Context.getCacheDir()`).
    pub internal_cache_dir: Option<String>,
    /// `Environment.getExternalStorageState()` value, or `not-applicable` on desktop.
    pub external_storage_state: String,
    /// Whether the external storage volume is emulated.
    pub external_storage_emulated: Option<bool>,
    /// Every directory returned by `Context.getExternalFilesDirs(null)`.
    pub external_files_dirs: Vec<String>,
    /// Free bytes on the internal data volume, when the platform reports it.
    #[specta(type = Option<specta_typescript::Number>)]
    pub internal_available_bytes: Option<u64>,
    /// Total bytes on the internal data volume, when the platform reports it.
    #[specta(type = Option<specta_typescript::Number>)]
    pub internal_total_bytes: Option<u64>,
    /// Free bytes on the app-specific external volume, when available.
    #[specta(type = Option<specta_typescript::Number>)]
    pub external_available_bytes: Option<u64>,
    /// Total bytes on the app-specific external volume, when available.
    #[specta(type = Option<specta_typescript::Number>)]
    pub external_total_bytes: Option<u64>,
}

/// Device identity facts, used for ADR measurements on Android.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceInfo {
    /// `Build.VERSION.SDK_INT`.
    pub api_level: u32,
    /// `Build.MODEL`.
    pub model: String,
    /// `Build.MANUFACTURER`.
    pub manufacturer: String,
    /// `Build.DEVICE`.
    pub device: String,
    /// `Build.VERSION.RELEASE`.
    pub release: String,
}

/// Launch parameters read from the activity intent (Android) or CLI flags (desktop).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct LaunchConfig {
    /// Intent action on Android, `desktop-cli` on desktop, empty when absent.
    pub action: String,
    /// Whether any hello-specific extra or flag was supplied.
    pub has_extras: bool,
    /// `swarm_hello_url` extra or `--hello-url` flag; empty when absent.
    pub url: String,
    /// `swarm_auto_start` extra or `--hello-auto-start` flag.
    pub auto_start: bool,
    /// `swarm_rate_limit_bps` extra or `--hello-rate-limit-bps` flag; zero means unlimited.
    #[specta(type = specta_typescript::Number)]
    pub rate_limit_bps: u64,
    /// `swarm_wifi_only` extra or `--hello-wifi-only` flag.
    pub wifi_only: bool,
}

/// Parameters for starting or refreshing the foreground-service notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ForegroundRequest {
    /// Notification title.
    pub title: String,
    /// Notification body text.
    pub text: String,
    /// Whether the notification should offer Resume instead of Pause.
    pub paused: bool,
}

/// Snapshot of the foreground service and its notification-action counters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ServiceState {
    /// Whether the service is currently in the foreground.
    pub running: bool,
    /// Whether the notification currently offers Resume instead of Pause.
    pub paused: bool,
    /// Wall-clock milliseconds when the current foreground run started.
    #[specta(type = specta_typescript::Number)]
    pub started_at_ms: u64,
    /// Last lifecycle action: `start`, `pause`, `resume`, `stop`, `timeout`, or `none`.
    pub last_action: String,
    /// Monotonic counter incremented for every notification action and start.
    #[specta(type = specta_typescript::Number)]
    pub action_seq: u64,
    /// Number of times the service entered the foreground.
    pub start_count: u32,
    /// Number of explicit stop requests observed by the service.
    pub stop_count: u32,
    /// Number of times the service instance was destroyed.
    pub destroyed_count: u32,
    /// Whether the system reported that the `dataSync` time budget was exhausted.
    pub timed_out: bool,
    /// Number of `onTimeout` callbacks received so far.
    pub timeout_count: u32,
    /// Last foreground-start failure recorded by the service, empty when none.
    pub last_start_error: String,
    /// Title currently shown in the notification.
    pub title: String,
    /// Body text currently shown in the notification.
    pub text: String,
    /// Wall-clock milliseconds of the last state change.
    #[specta(type = specta_typescript::Number)]
    pub updated_at_ms: u64,
}

/// Primary network transport reported by Android.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum NetworkTransport {
    /// No active network.
    #[default]
    None,
    /// Wi-Fi.
    Wifi,
    /// Cellular.
    Cellular,
    /// Ethernet.
    Ethernet,
    /// A VPN transport.
    Vpn,
    /// Bluetooth tethering.
    Bluetooth,
    /// USB tethering.
    Usb,
    /// Any other transport.
    Other,
}

impl NetworkTransport {
    /// Parses a transport name sent by the native plugin; unknown names map to `Other`.
    pub fn from_name(name: &str) -> Self {
        match name {
            "none" => Self::None,
            "wifi" => Self::Wifi,
            "cellular" => Self::Cellular,
            "ethernet" => Self::Ethernet,
            "vpn" => Self::Vpn,
            "bluetooth" => Self::Bluetooth,
            "usb" => Self::Usb,
            _ => Self::Other,
        }
    }
}

impl<'de> Deserialize<'de> for NetworkTransport {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let name = String::deserialize(deserializer)?;
        Ok(Self::from_name(&name))
    }
}

/// Network facts used by the Wi-Fi-only toggle prototype.
// The bools mirror the four flags read from `NetworkCapabilities` one-to-one so
// the JSON payload stays flat; grouping them would only add a nested struct.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkStatus {
    /// Whether the active network reports the INTERNET capability.
    pub connected: bool,
    /// Primary transport, preferring Wi-Fi over metered transports.
    pub transport: NetworkTransport,
    /// Whether the active network reports the VALIDATED capability.
    pub validated: bool,
    /// Whether the active network is metered.
    pub metered: bool,
    /// Whether a VPN transport is active on the current network.
    pub vpn_active: bool,
    /// Every transport reported on the active network.
    pub available_transports: Vec<NetworkTransport>,
}

/// State of one runtime permission alias declared by the plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default, specta::Type)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionState {
    /// The permission is granted.
    Granted,
    /// The permission was permanently denied.
    Denied,
    /// The user can be prompted.
    Prompt,
    /// The user can be prompted and a rationale should be shown.
    PromptWithRationale,
    /// The state is unknown or not applicable on this API level.
    #[default]
    Unknown,
}

impl PermissionState {
    /// Parses the state string produced by the Tauri Android plugin.
    pub fn from_name(name: &str) -> Self {
        match name {
            "granted" => Self::Granted,
            "denied" => Self::Denied,
            "prompt" => Self::Prompt,
            "prompt-with-rationale" => Self::PromptWithRationale,
            _ => Self::Unknown,
        }
    }
}

impl<'de> Deserialize<'de> for PermissionState {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let name = String::deserialize(deserializer)?;
        Ok(Self::from_name(&name))
    }
}

/// Runtime permission states for the aliases declared by the platform plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct PermissionStates {
    /// `POST_NOTIFICATIONS` (Android 13+).
    pub post_notification: PermissionState,
    /// `ACCESS_LOCAL_NETWORK` (enforced for apps targeting Android 17 / API 37+).
    pub local_network: PermissionState,
}

impl PermissionStates {
    /// Whether notifications are allowed to be posted.
    pub fn notifications_granted(&self) -> bool {
        self.post_notification == PermissionState::Granted
    }

    /// Whether local-network access has been granted.
    pub fn local_network_granted(&self) -> bool {
        self.local_network == PermissionState::Granted
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{NetworkStatus, NetworkTransport, PermissionState, PermissionStates};

    #[test]
    fn transport_names_round_trip_and_unknown_falls_back() {
        assert_eq!(NetworkTransport::from_name("wifi"), NetworkTransport::Wifi);
        assert_eq!(
            NetworkTransport::from_name("cellular"),
            NetworkTransport::Cellular
        );
        assert_eq!(
            NetworkTransport::from_name("satellite"),
            NetworkTransport::Other
        );
        let parsed: NetworkStatus = serde_json::from_value(json!({
            "connected": true,
            "transport": "ethernet",
            "validated": true,
            "metered": false,
            "vpnActive": false,
            "availableTransports": ["wifi", "ethernet", "unknown"]
        }))
        .expect("network status should deserialize");
        assert_eq!(parsed.transport, NetworkTransport::Ethernet);
        assert_eq!(
            parsed.available_transports,
            vec![
                NetworkTransport::Wifi,
                NetworkTransport::Ethernet,
                NetworkTransport::Other
            ]
        );
    }

    #[test]
    fn permission_states_parse_tauri_plugin_payload() {
        let parsed: PermissionStates = serde_json::from_value(json!({
            "postNotification": "granted",
            "localNetwork": "prompt-with-rationale",
            "unexpected": "ignored"
        }))
        .expect("permission payload should deserialize");
        assert_eq!(parsed.post_notification, PermissionState::Granted);
        assert_eq!(parsed.local_network, PermissionState::PromptWithRationale);
        assert!(parsed.notifications_granted());
        assert!(!parsed.local_network_granted());
    }

    #[test]
    fn permission_states_tolerate_missing_and_unknown_values() {
        let parsed: PermissionStates =
            serde_json::from_value(json!({ "postNotification": "new-state" }))
                .expect("partial payload should deserialize");
        assert_eq!(parsed.post_notification, PermissionState::Unknown);
        assert_eq!(parsed.local_network, PermissionState::Unknown);
    }
}
