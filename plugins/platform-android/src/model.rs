//! Serializable data exchanged between the Rust shell and the native platform plugin.

use std::path::PathBuf;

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

impl StorageInfo {
    /// Resolves the engine workspace root for Android storage.
    ///
    /// External app-specific storage is preferred while the shared volume is
    /// mounted read-write; otherwise the app-private internal files directory
    /// is the fallback so transfers keep working when external storage is
    /// unmounted. Returns `None` when neither directory is reported.
    #[must_use]
    pub fn app_storage_root(&self) -> Option<PathBuf> {
        let external = self
            .app_specific_external_dir
            .as_deref()
            .filter(|dir| !dir.is_empty());
        if self.external_storage_state == "mounted"
            && let Some(dir) = external
        {
            return Some(PathBuf::from(dir));
        }
        if self.internal_files_dir.is_empty() {
            None
        } else {
            Some(PathBuf::from(&self.internal_files_dir))
        }
    }

    /// Free bytes on the volume backing [`Self::app_storage_root`].
    ///
    /// Matches the same external/internals selection so the low-storage guard
    /// observes the volume the engine actually writes to.
    #[must_use]
    pub fn available_bytes_for_storage(&self) -> Option<u64> {
        let external = self
            .app_specific_external_dir
            .as_deref()
            .filter(|dir| !dir.is_empty());
        if self.external_storage_state == "mounted" && external.is_some() {
            self.external_available_bytes
        } else {
            self.internal_available_bytes
        }
    }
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

/// Edge insets reserved by the Android system bars and display cutout.
///
/// Values are density-independent pixels (Android `dp`, which match WebView
/// CSS pixels at default zoom) so the UI can apply them directly as CSS lengths.
/// On desktop every edge is zero.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct SafeAreaInsets {
    /// Inset from the top edge (status bar or cutout).
    pub top: f64,
    /// Inset from the right edge (navigation bar, cutout, or gesture area).
    pub right: f64,
    /// Inset from the bottom edge (navigation bar or gesture area).
    pub bottom: f64,
    /// Inset from the left edge (navigation bar, cutout, or gesture area).
    pub left: f64,
}

/// Largest safe-area inset accepted from the platform bridge, in CSS pixels.
pub const MAX_SAFE_AREA_INSET: f64 = 200.0;

impl SafeAreaInsets {
    /// Clamps every edge to a finite, non-negative value within the bridge cap.
    ///
    /// Kotlin reports `dp` as a float, so negative, non-finite, or implausibly
    /// large values are treated as zero or capped instead of reaching CSS.
    #[must_use]
    pub fn sanitized(self) -> Self {
        fn edge(value: f64) -> f64 {
            if value.is_finite() {
                value.clamp(0.0, MAX_SAFE_AREA_INSET)
            } else {
                0.0
            }
        }
        Self {
            top: edge(self.top),
            right: edge(self.right),
            bottom: edge(self.bottom),
            left: edge(self.left),
        }
    }
}

/// Color roles for one light or dark Android system dynamic-color scheme.
///
/// Every field is a `#rrggbb` RGB value reported by
/// `PlatformPlugin.getDynamicColor`; the role names match the design system's
/// camelCase color roles. Values are normalized to lowercase by
/// [`Self::sanitized`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct DynamicColorScheme {
    /// Primary accent role.
    pub primary: String,
    /// Content color placed on `primary`.
    pub on_primary: String,
    /// Primary container role.
    pub primary_container: String,
    /// Content color placed on `primary_container`.
    pub on_primary_container: String,
    /// Secondary accent role.
    pub secondary: String,
    /// Content color placed on `secondary`.
    pub on_secondary: String,
    /// Secondary container role.
    pub secondary_container: String,
    /// Content color placed on `secondary_container`.
    pub on_secondary_container: String,
    /// Tertiary accent role.
    pub tertiary: String,
    /// Content color placed on `tertiary`.
    pub on_tertiary: String,
    /// Tertiary container role.
    pub tertiary_container: String,
    /// Content color placed on `tertiary_container`.
    pub on_tertiary_container: String,
    /// Error accent role.
    pub error: String,
    /// Content color placed on `error`.
    pub on_error: String,
    /// Error container role.
    pub error_container: String,
    /// Content color placed on `error_container`.
    pub on_error_container: String,
    /// Background role behind surfaces.
    pub background: String,
    /// Content color placed on `background`.
    pub on_background: String,
    /// Default surface role.
    pub surface: String,
    /// Content color placed on `surface`.
    pub on_surface: String,
    /// Alternate surface variant role.
    pub surface_variant: String,
    /// Content color placed on `surface_variant`.
    pub on_surface_variant: String,
    /// Dimmed surface role.
    pub surface_dim: String,
    /// Bright surface role.
    pub surface_bright: String,
    /// Lowest surface container role.
    pub surface_container_lowest: String,
    /// Low surface container role.
    pub surface_container_low: String,
    /// Default surface container role.
    pub surface_container: String,
    /// High surface container role.
    pub surface_container_high: String,
    /// Highest surface container role.
    pub surface_container_highest: String,
    /// Outline role.
    pub outline: String,
    /// Variant outline role.
    pub outline_variant: String,
    /// Inverse surface role.
    pub inverse_surface: String,
    /// Content color placed on `inverse_surface`.
    pub inverse_on_surface: String,
    /// Inverse primary role.
    pub inverse_primary: String,
    /// Shadow role.
    pub shadow: String,
    /// Scrim role.
    pub scrim: String,
    /// Surface tint role.
    pub surface_tint: String,
}

impl DynamicColorScheme {
    /// Validates every role as `#rrggbb` and normalizes it to lowercase.
    ///
    /// Returns `None` when any role is missing, empty, or malformed so a
    /// partial native palette can never reach CSS variables.
    #[must_use]
    pub fn sanitized(self) -> Option<Self> {
        Some(Self {
            primary: normalize_dynamic_hex(&self.primary)?,
            on_primary: normalize_dynamic_hex(&self.on_primary)?,
            primary_container: normalize_dynamic_hex(&self.primary_container)?,
            on_primary_container: normalize_dynamic_hex(&self.on_primary_container)?,
            secondary: normalize_dynamic_hex(&self.secondary)?,
            on_secondary: normalize_dynamic_hex(&self.on_secondary)?,
            secondary_container: normalize_dynamic_hex(&self.secondary_container)?,
            on_secondary_container: normalize_dynamic_hex(&self.on_secondary_container)?,
            tertiary: normalize_dynamic_hex(&self.tertiary)?,
            on_tertiary: normalize_dynamic_hex(&self.on_tertiary)?,
            tertiary_container: normalize_dynamic_hex(&self.tertiary_container)?,
            on_tertiary_container: normalize_dynamic_hex(&self.on_tertiary_container)?,
            error: normalize_dynamic_hex(&self.error)?,
            on_error: normalize_dynamic_hex(&self.on_error)?,
            error_container: normalize_dynamic_hex(&self.error_container)?,
            on_error_container: normalize_dynamic_hex(&self.on_error_container)?,
            background: normalize_dynamic_hex(&self.background)?,
            on_background: normalize_dynamic_hex(&self.on_background)?,
            surface: normalize_dynamic_hex(&self.surface)?,
            on_surface: normalize_dynamic_hex(&self.on_surface)?,
            surface_variant: normalize_dynamic_hex(&self.surface_variant)?,
            on_surface_variant: normalize_dynamic_hex(&self.on_surface_variant)?,
            surface_dim: normalize_dynamic_hex(&self.surface_dim)?,
            surface_bright: normalize_dynamic_hex(&self.surface_bright)?,
            surface_container_lowest: normalize_dynamic_hex(&self.surface_container_lowest)?,
            surface_container_low: normalize_dynamic_hex(&self.surface_container_low)?,
            surface_container: normalize_dynamic_hex(&self.surface_container)?,
            surface_container_high: normalize_dynamic_hex(&self.surface_container_high)?,
            surface_container_highest: normalize_dynamic_hex(&self.surface_container_highest)?,
            outline: normalize_dynamic_hex(&self.outline)?,
            outline_variant: normalize_dynamic_hex(&self.outline_variant)?,
            inverse_surface: normalize_dynamic_hex(&self.inverse_surface)?,
            inverse_on_surface: normalize_dynamic_hex(&self.inverse_on_surface)?,
            inverse_primary: normalize_dynamic_hex(&self.inverse_primary)?,
            shadow: normalize_dynamic_hex(&self.shadow)?,
            scrim: normalize_dynamic_hex(&self.scrim)?,
            surface_tint: normalize_dynamic_hex(&self.surface_tint)?,
        })
    }
}

/// Android system dynamic-color schemes reported by `getDynamicColor`.
///
/// `available` is true only when both `light` and `dark` schemes are present
/// and every role in both is a valid `#rrggbb` value. Older Android releases
/// and non-Android platforms report `available: false` with both schemes
/// `None`, and the UI falls back to the seed palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct DynamicColor {
    /// Whether the platform reported a complete system palette.
    pub available: bool,
    /// Roles for the system light scheme.
    pub light: Option<DynamicColorScheme>,
    /// Roles for the system dark scheme.
    pub dark: Option<DynamicColorScheme>,
}

impl DynamicColor {
    /// Returns an unavailable payload unless both schemes are complete and valid.
    ///
    /// Valid roles are normalized to lowercase `#rrggbb`; any malformed role
    /// discards the whole palette so the UI keeps the seed tokens instead of
    /// mixing partial system colors with the default theme.
    #[must_use]
    pub fn sanitized(self) -> Self {
        if !self.available {
            return Self::default();
        }
        let (Some(light), Some(dark)) = (
            self.light.and_then(DynamicColorScheme::sanitized),
            self.dark.and_then(DynamicColorScheme::sanitized),
        ) else {
            return Self::default();
        };
        Self {
            available: true,
            light: Some(light),
            dark: Some(dark),
        }
    }
}

/// Validates and normalizes one `#rrggbb` color role.
fn normalize_dynamic_hex(value: &str) -> Option<String> {
    if value.len() != 7 {
        return None;
    }
    let digits = value.strip_prefix('#')?;
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(value.to_ascii_lowercase())
}

/// Largest `.torrent` payload accepted from the Android bridge, in bytes.
///
/// Matches the shell's DTO limit so a shared file is never decoded past the
/// size the shell would reject anyway.
pub const MAX_EXTERNAL_INTENT_FILE_BYTES: usize = 16 * 1024 * 1024;

/// One external source delivered to the app through an Android intent.
///
/// `kind` is `magnet` (with `text` set) or `file` (with `file_name` and
/// `file_base64` set, the canonical padded Base64 encoding of the `.torrent`
/// bytes). The fields a kind does not use are `None` or empty. The payload is
/// untrusted until the shell validates and normalizes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ExternalIntent {
    /// `magnet` or `file`.
    pub kind: String,
    /// Magnet URI text for `magnet` intents; empty for files.
    pub text: String,
    /// Display name reported by the content provider for `file` intents.
    pub file_name: Option<String>,
    /// Canonical padded Base64 of the `.torrent` bytes for `file` intents.
    pub file_base64: Option<String>,
}

impl ExternalIntent {
    /// Decodes the optional Base64 `.torrent` payload with strict validation.
    ///
    /// The encoded length is checked before decoding so a hostile or corrupted
    /// bridge payload cannot allocate more than the limit allows.
    ///
    /// # Errors
    ///
    /// Returns a stable rule token: `too_large` when the encoded text or the
    /// decoded bytes exceed [`MAX_EXTERNAL_INTENT_FILE_BYTES`], `empty` when a
    /// present payload decodes to zero bytes, and `invalid_base64` when the
    /// text is not canonical padded standard Base64.
    pub fn decode_file_base64(&self) -> Result<Option<Vec<u8>>, &'static str> {
        self.file_base64
            .as_deref()
            .map(|encoded| decode_base64_bounded(encoded, MAX_EXTERNAL_INTENT_FILE_BYTES))
            .transpose()
    }
}

/// Batch of ready external intents returned by `takeExternalIntents`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ExternalIntents {
    /// Ready intents, oldest first.
    pub intents: Vec<ExternalIntent>,
}

/// Decodes canonical padded Standard Base64 into at most `max_bytes` bytes.
fn decode_base64_bounded(encoded: &str, max_bytes: usize) -> Result<Vec<u8>, &'static str> {
    use base64::prelude::{BASE64_STANDARD, Engine as _};

    let max_encoded_len = max_bytes.div_ceil(3).saturating_mul(4);
    if encoded.len() > max_encoded_len {
        return Err("too_large");
    }
    let bytes = BASE64_STANDARD
        .decode(encoded)
        .map_err(|_| "invalid_base64")?;
    if bytes.is_empty() {
        return Err("empty");
    }
    if bytes.len() > max_bytes {
        return Err("too_large");
    }
    Ok(bytes)
}

/// Parameters for starting or refreshing the foreground-service notification.
///
/// The notification text is composed on Android from localized string
/// resources using these structured fields, so the Rust shell never handles
/// user-facing prose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ForegroundRequest {
    /// Number of torrents currently downloading.
    pub downloading: u32,
    /// Number of torrents currently seeding.
    pub seeding: u32,
    /// Number of torrents waiting for a queue slot.
    pub queued: u32,
    /// Whether the notification should offer Resume instead of Pause.
    pub paused: bool,
    /// Active transfer restriction token (`wifi_only`, `battery`,
    /// `low_storage`), or empty when transfers are not held back.
    pub waiting_reason: String,
    /// Aggregate download rate in bytes per second.
    #[specta(type = specta_typescript::Number)]
    pub download_bps: u64,
    /// Aggregate upload rate in bytes per second.
    #[specta(type = specta_typescript::Number)]
    pub upload_bps: u64,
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
    /// Number of torrents currently downloading in the notification.
    pub downloading: u32,
    /// Number of torrents currently seeding in the notification.
    pub seeding: u32,
    /// Number of torrents waiting for a queue slot in the notification.
    pub queued: u32,
    /// Active transfer restriction token shown in the notification.
    pub waiting_reason: String,
    /// Aggregate download rate shown in the notification.
    #[specta(type = specta_typescript::Number)]
    pub download_bps: u64,
    /// Aggregate upload rate shown in the notification.
    #[specta(type = specta_typescript::Number)]
    pub upload_bps: u64,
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
    /// Monotonic counter incremented whenever the network callback snapshot changes.
    #[specta(type = specta_typescript::Number)]
    pub change_seq: u64,
}

/// Battery facts reported by the platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct BatteryStatus {
    /// Battery percentage as reported (`0..=100`), or `None` when unknown.
    pub percent: Option<i32>,
    /// Whether the device is charging (including full).
    pub charging: bool,
    /// Whether the system battery saver is enabled.
    pub saver: bool,
    /// Whether the system is in Doze (device idle) mode.
    pub device_idle: bool,
}

impl BatteryStatus {
    /// Normalized battery percentage (`0..=100`), rejecting unknown/negative
    /// and clamping values above 100.
    #[must_use]
    pub fn normalized_percent(&self) -> Option<u8> {
        let percent = self.percent?;
        if percent < 0 {
            return None;
        }
        u8::try_from(percent.min(100)).ok()
    }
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

    use super::{
        BatteryStatus, DynamicColor, DynamicColorScheme, ExternalIntent, ExternalIntents,
        ForegroundRequest, MAX_EXTERNAL_INTENT_FILE_BYTES, NetworkStatus, NetworkTransport,
        PermissionState, PermissionStates, ServiceState, StorageInfo, decode_base64_bounded,
    };

    const DYNAMIC_COLOR_ROLES: [&str; 37] = [
        "primary",
        "onPrimary",
        "primaryContainer",
        "onPrimaryContainer",
        "secondary",
        "onSecondary",
        "secondaryContainer",
        "onSecondaryContainer",
        "tertiary",
        "onTertiary",
        "tertiaryContainer",
        "onTertiaryContainer",
        "error",
        "onError",
        "errorContainer",
        "onErrorContainer",
        "background",
        "onBackground",
        "surface",
        "onSurface",
        "surfaceVariant",
        "onSurfaceVariant",
        "surfaceDim",
        "surfaceBright",
        "surfaceContainerLowest",
        "surfaceContainerLow",
        "surfaceContainer",
        "surfaceContainerHigh",
        "surfaceContainerHighest",
        "outline",
        "outlineVariant",
        "inverseSurface",
        "inverseOnSurface",
        "inversePrimary",
        "shadow",
        "scrim",
        "surfaceTint",
    ];

    fn dynamic_color_payload(light: &str, dark: &str) -> serde_json::Value {
        let scheme = |hex: &str| {
            serde_json::Value::Object(
                DYNAMIC_COLOR_ROLES
                    .iter()
                    .map(|role| ((*role).to_owned(), json!(hex)))
                    .collect(),
            )
        };
        json!({
            "available": true,
            "light": scheme(light),
            "dark": scheme(dark),
        })
    }

    fn storage(
        external: Option<&str>,
        state: &str,
        internal: &str,
        internal_available: Option<u64>,
        external_available: Option<u64>,
    ) -> StorageInfo {
        StorageInfo {
            platform: "android".into(),
            app_specific_external_dir: external.map(str::to_owned),
            internal_files_dir: internal.to_owned(),
            internal_cache_dir: None,
            external_storage_state: state.into(),
            external_storage_emulated: Some(true),
            external_files_dirs: Vec::new(),
            internal_available_bytes: internal_available,
            internal_total_bytes: None,
            external_available_bytes: external_available,
            external_total_bytes: None,
        }
    }

    #[test]
    fn storage_root_prefers_mounted_external_and_falls_back_to_internal() {
        let mounted = storage(
            Some("/storage/emulated/0/Android/data/dev.swarm.client/files"),
            "mounted",
            "/data/user/0/dev.swarm.client/files",
            Some(100),
            Some(200),
        );
        assert_eq!(
            mounted.app_storage_root(),
            Some(std::path::PathBuf::from(
                "/storage/emulated/0/Android/data/dev.swarm.client/files"
            ))
        );
        assert_eq!(mounted.available_bytes_for_storage(), Some(200));

        let unmounted = storage(
            Some("/storage/emulated/0/Android/data/dev.swarm.client/files"),
            "unmounted",
            "/data/user/0/dev.swarm.client/files",
            Some(100),
            Some(200),
        );
        assert_eq!(
            unmounted.app_storage_root(),
            Some(std::path::PathBuf::from(
                "/data/user/0/dev.swarm.client/files"
            ))
        );
        assert_eq!(unmounted.available_bytes_for_storage(), Some(100));

        let read_only = storage(
            Some("/storage/emulated/0/Android/data/dev.swarm.client/files"),
            "mounted_ro",
            "/data/user/0/dev.swarm.client/files",
            Some(100),
            Some(200),
        );
        assert_eq!(
            read_only.app_storage_root(),
            Some(std::path::PathBuf::from(
                "/data/user/0/dev.swarm.client/files"
            ))
        );
        assert_eq!(read_only.available_bytes_for_storage(), Some(100));
    }

    #[test]
    fn storage_root_falls_back_when_external_path_is_absent_or_empty() {
        let absent = storage(
            None,
            "mounted",
            "/data/user/0/dev.swarm.client/files",
            Some(100),
            Some(200),
        );
        assert_eq!(
            absent.app_storage_root(),
            Some(std::path::PathBuf::from(
                "/data/user/0/dev.swarm.client/files"
            ))
        );
        assert_eq!(absent.available_bytes_for_storage(), Some(100));

        let empty = storage(
            Some(""),
            "mounted",
            "/data/user/0/dev.swarm.client/files",
            Some(100),
            Some(200),
        );
        assert_eq!(
            empty.app_storage_root(),
            Some(std::path::PathBuf::from(
                "/data/user/0/dev.swarm.client/files"
            ))
        );
        assert_eq!(empty.available_bytes_for_storage(), Some(100));

        let neither = storage(None, "mounted", "", Some(100), None);
        assert_eq!(neither.app_storage_root(), None);
        assert_eq!(neither.available_bytes_for_storage(), Some(100));
    }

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
        assert_eq!(parsed.change_seq, 0);
        let serialized = serde_json::to_value(&parsed).expect("network status should serialize");
        assert_eq!(serialized.get("changeSeq"), Some(&json!(0)));
    }

    #[test]
    fn battery_status_normalizes_percent_and_serializes_camel_case() {
        let unknown = BatteryStatus {
            percent: None,
            charging: true,
            saver: false,
            device_idle: false,
        };
        assert_eq!(unknown.normalized_percent(), None);
        let negative = BatteryStatus {
            percent: Some(-5),
            ..BatteryStatus::default()
        };
        assert_eq!(negative.normalized_percent(), None);
        let low = BatteryStatus {
            percent: Some(0),
            ..BatteryStatus::default()
        };
        assert_eq!(low.normalized_percent(), Some(0));
        let normal = BatteryStatus {
            percent: Some(57),
            ..BatteryStatus::default()
        };
        assert_eq!(normal.normalized_percent(), Some(57));
        let over = BatteryStatus {
            percent: Some(300),
            ..BatteryStatus::default()
        };
        assert_eq!(over.normalized_percent(), Some(100));
        let serialized = serde_json::to_value(normal).expect("battery status should serialize");
        assert_eq!(serialized.get("percent"), Some(&json!(57)));
        assert_eq!(serialized.get("charging"), Some(&json!(false)));
        assert_eq!(serialized.get("saver"), Some(&json!(false)));
        assert_eq!(serialized.get("deviceIdle"), Some(&json!(false)));
        let parsed: BatteryStatus = serde_json::from_value(json!({
            "percent": null,
            "charging": true,
            "saver": true,
            "deviceIdle": true
        }))
        .expect("battery status should deserialize");
        assert_eq!(parsed.percent, None);
        assert!(parsed.charging);
        assert!(parsed.saver);
        assert!(parsed.device_idle);
        let without_idle: BatteryStatus = serde_json::from_value(json!({
            "percent": 50
        }))
        .expect("battery status defaults a missing deviceIdle");
        assert!(!without_idle.device_idle);
    }

    #[test]
    fn foreground_request_uses_structured_localized_fields() {
        let request = ForegroundRequest {
            downloading: 2,
            seeding: 1,
            queued: 3,
            paused: false,
            waiting_reason: "wifi_only".into(),
            download_bps: 1024,
            upload_bps: 512,
        };
        let serialized = serde_json::to_value(&request).expect("foreground request serializes");
        assert_eq!(serialized.get("downloading"), Some(&json!(2)));
        assert_eq!(serialized.get("seeding"), Some(&json!(1)));
        assert_eq!(serialized.get("queued"), Some(&json!(3)));
        assert_eq!(serialized.get("paused"), Some(&json!(false)));
        assert_eq!(serialized.get("waitingReason"), Some(&json!("wifi_only")));
        assert_eq!(serialized.get("downloadBps"), Some(&json!(1024)));
        assert_eq!(serialized.get("uploadBps"), Some(&json!(512)));
        assert!(serialized.get("title").is_none());
        assert!(serialized.get("text").is_none());
        let parsed: ForegroundRequest = serde_json::from_value(json!({ "downloading": 1 }))
            .expect("partial request uses defaults");
        assert_eq!(parsed.downloading, 1);
        assert_eq!(parsed.seeding, 0);
        assert_eq!(parsed.waiting_reason, "");
    }

    #[test]
    fn service_state_reports_structured_fields_without_title_text() {
        let state = ServiceState {
            running: true,
            paused: true,
            last_action: "pause".into(),
            downloading: 2,
            seeding: 1,
            queued: 3,
            waiting_reason: "battery".into(),
            download_bps: 4096,
            upload_bps: 2048,
            ..ServiceState::default()
        };
        let serialized = serde_json::to_value(&state).expect("service state serializes");
        assert_eq!(serialized.get("downloading"), Some(&json!(2)));
        assert_eq!(serialized.get("seeding"), Some(&json!(1)));
        assert_eq!(serialized.get("queued"), Some(&json!(3)));
        assert_eq!(serialized.get("waitingReason"), Some(&json!("battery")));
        assert_eq!(serialized.get("downloadBps"), Some(&json!(4096)));
        assert_eq!(serialized.get("uploadBps"), Some(&json!(2048)));
        assert!(serialized.get("title").is_none());
        assert!(serialized.get("text").is_none());
        let parsed: ServiceState = serde_json::from_value(json!({
            "running": true,
            "startCount": 4,
            "waitingReason": "wifi_only"
        }))
        .expect("service state deserializes defaults");
        assert_eq!(parsed.start_count, 4);
        assert_eq!(parsed.waiting_reason, "wifi_only");
        assert_eq!(parsed.download_bps, 0);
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

    #[test]
    fn external_intent_deserializes_camel_case_batch_and_defaults() {
        let parsed: ExternalIntents = serde_json::from_value(json!({
            "intents": [
                {
                    "kind": "file",
                    "text": "",
                    "fileName": "Ubuntu.torrent",
                    "fileBase64": "AAEC+v8="
                },
                { "kind": "magnet", "text": "magnet:?xt=urn:btih:abc" }
            ]
        }))
        .expect("intent batch deserializes");
        assert_eq!(parsed.intents.len(), 2);
        let file = parsed.intents.first().expect("file intent");
        assert_eq!(file.kind, "file");
        assert_eq!(file.file_name.as_deref(), Some("Ubuntu.torrent"));
        assert_eq!(file.file_base64.as_deref(), Some("AAEC+v8="));
        let magnet = parsed.intents.get(1).expect("magnet intent");
        assert_eq!(magnet.kind, "magnet");
        assert_eq!(magnet.file_name, None);
        assert_eq!(magnet.file_base64, None);

        let empty: ExternalIntents =
            serde_json::from_value(json!({})).expect("missing intents defaults to empty");
        assert_eq!(empty.intents, Vec::new());

        let serialized = serde_json::to_value(magnet).expect("magnet intent should serialize");
        assert_eq!(serialized.get("fileBase64"), Some(&json!(null)));
        assert!(serialized.get("file_base64").is_none());
    }

    #[test]
    fn external_intent_decodes_canonical_base64_only() {
        let magnet = ExternalIntent {
            kind: "magnet".into(),
            text: "magnet:?xt=urn:btih:abc".into(),
            ..ExternalIntent::default()
        };
        assert_eq!(magnet.decode_file_base64(), Ok(None));

        let file = |encoded: &str| ExternalIntent {
            kind: "file".into(),
            file_name: Some("a.torrent".into()),
            file_base64: Some(encoded.into()),
            ..ExternalIntent::default()
        };
        assert_eq!(
            file("AAEC+v8=").decode_file_base64(),
            Ok(Some(vec![0, 1, 2, 250, 255]))
        );
        assert_eq!(file("").decode_file_base64(), Err("empty"));
        assert_eq!(file("AAEC+v8").decode_file_base64(), Err("invalid_base64"));
        assert_eq!(file("AB==").decode_file_base64(), Err("invalid_base64"));
        assert_eq!(file("!!!!").decode_file_base64(), Err("invalid_base64"));
        assert_eq!(file("AAEC v8=").decode_file_base64(), Err("invalid_base64"));
    }

    #[test]
    fn external_intent_decode_is_bounded_before_and_after_decoding() {
        assert_eq!(decode_base64_bounded("QUJD", 3), Ok(b"ABC".to_vec()));
        assert_eq!(decode_base64_bounded("QUJD", 2), Err("too_large"));
        assert_eq!(decode_base64_bounded("QUJDRA==", 1), Err("too_large"));
        assert_eq!(decode_base64_bounded("", 3), Err("empty"));
        assert_eq!(decode_base64_bounded("", 0), Err("empty"));
        let max_encoded = MAX_EXTERNAL_INTENT_FILE_BYTES.div_ceil(3).saturating_mul(4);
        assert_eq!(
            decode_base64_bounded(&"A".repeat(max_encoded + 1), MAX_EXTERNAL_INTENT_FILE_BYTES),
            Err("too_large")
        );
    }

    #[test]
    fn dynamic_color_sanitizes_complete_camel_case_palettes() {
        let payload = dynamic_color_payload("#AABBCC", "#ddeeff");
        let parsed: DynamicColor =
            serde_json::from_value(payload).expect("dynamic color payload deserializes");
        assert!(parsed.available);
        let sanitized = parsed.sanitized();
        assert!(sanitized.available);
        let light = sanitized.light.as_ref().expect("light scheme");
        assert_eq!(light.primary, "#aabbcc");
        assert_eq!(light.on_primary, "#aabbcc");
        assert_eq!(light.surface_container_highest, "#aabbcc");
        assert_eq!(light.surface_tint, "#aabbcc");
        let dark = sanitized.dark.as_ref().expect("dark scheme");
        assert_eq!(dark.primary, "#ddeeff");
        assert_eq!(dark.inverse_on_surface, "#ddeeff");

        let serialized = serde_json::to_value(&sanitized).expect("serialize dynamic color");
        assert_eq!(serialized.get("available"), Some(&json!(true)));
        assert_eq!(
            serialized
                .get("light")
                .and_then(|value| value.get("onPrimaryContainer")),
            Some(&json!("#aabbcc"))
        );
        assert!(
            serialized
                .get("light")
                .and_then(|value| value.get("on_primary_container"))
                .is_none()
        );
    }

    #[test]
    fn dynamic_color_rejects_missing_or_malformed_roles() {
        let unavailable = DynamicColor::default().sanitized();
        assert!(!unavailable.available);
        assert_eq!(unavailable.light, None);
        assert_eq!(unavailable.dark, None);
        let serialized = serde_json::to_value(&unavailable).expect("serialize unavailable");
        assert_eq!(serialized.get("available"), Some(&json!(false)));
        assert_eq!(serialized.get("light"), Some(&json!(null)));
        assert_eq!(serialized.get("dark"), Some(&json!(null)));

        for bad in [
            "", "#12345", "#1234567", "#gggggg", "red", "1234567", "#12345z",
        ] {
            let payload = dynamic_color_payload(bad, "#ddeeff");
            let parsed: DynamicColor =
                serde_json::from_value(payload).expect("payload should deserialize");
            let sanitized = parsed.sanitized();
            assert!(!sanitized.available, "bad hex {bad:?} must be rejected");
            assert_eq!(sanitized.light, None);
            assert_eq!(sanitized.dark, None);
        }

        let missing_role =
            json!({ "available": true, "light": { "primary": "#aabbcc" }, "dark": {} });
        let parsed: DynamicColor =
            serde_json::from_value(missing_role).expect("partial payload is tolerated");
        assert!(!parsed.sanitized().available);

        let mut without_surface_tint = dynamic_color_payload("#aabbcc", "#ddeeff");
        if let Some(light) = without_surface_tint
            .get_mut("light")
            .and_then(|value| value.as_object_mut())
        {
            light.remove("surfaceTint");
        }
        let parsed: DynamicColor =
            serde_json::from_value(without_surface_tint).expect("missing role is tolerated");
        assert!(!parsed.sanitized().available);

        let palette = dynamic_color_payload("#aabbcc", "#ddeeff");
        let explicitly_unavailable: DynamicColor = serde_json::from_value(json!({
            "available": false,
            "light": palette.get("light"),
            "dark": palette.get("dark"),
        }))
        .expect("unavailable payload deserializes");
        assert!(!explicitly_unavailable.sanitized().available);
    }

    #[test]
    fn dynamic_color_scheme_deserializes_with_defaults() {
        let scheme: DynamicColorScheme = serde_json::from_value(json!({ "primary": "#AABBCC" }))
            .expect("partial scheme is tolerated by serde defaults");
        assert_eq!(scheme.primary, "#AABBCC");
        assert_eq!(scheme.secondary, "");
    }
}
