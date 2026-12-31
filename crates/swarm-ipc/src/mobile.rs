//! Mobile shell DTOs: persisted transfer restrictions, live Android platform
//! status (network, battery, storage, permissions, foreground service), and
//! runtime permission requests.
//!
//! The transfer policy itself lives in `swarm-core`; these types only carry
//! persisted preferences to the core and report the shell's observations back
//! to the UI.

use serde::{Deserialize, Serialize};
use specta::Type;
use swarm_core::{LOW_STORAGE_THRESHOLD_BYTES, MobileSettings, TransferBlocker};
use swarm_domain::AppError;

/// Error code when a mobile-only operation is requested on another platform.
pub const CODE_MOBILE_UNSUPPORTED: &str = "mobile_unsupported";
/// Message key for [`CODE_MOBILE_UNSUPPORTED`].
pub const MESSAGE_MOBILE_UNSUPPORTED: &str = "error.mobile.unsupported";
/// Error code when an Android runtime permission request fails.
pub const CODE_MOBILE_PERMISSION_FAILED: &str = "mobile_permission_failed";
/// Message key for [`CODE_MOBILE_PERMISSION_FAILED`].
pub const MESSAGE_MOBILE_PERMISSION_FAILED: &str = "error.mobile.permission_failed";
/// Error code when the mobile shell controller is unavailable.
pub const CODE_MOBILE_UNAVAILABLE: &str = "mobile_unavailable";
/// Message key for [`CODE_MOBILE_UNAVAILABLE`].
pub const MESSAGE_MOBILE_UNAVAILABLE: &str = "error.mobile.unavailable";

/// Rule token when the operation targets a non-Android platform.
pub const RULE_MOBILE_NOT_ANDROID: &str = "not_android";
/// Rule token when the mobile controller actor has stopped.
pub const RULE_MOBILE_CONTROLLER: &str = "controller";
/// Rule token when a permission request is already in progress.
pub const RULE_MOBILE_PERMISSION_BUSY: &str = "busy";
/// Rule token when the Android platform rejected a permission request.
pub const RULE_MOBILE_PERMISSION_REJECTED: &str = "rejected";
/// Rule token when a platform call failed before a response was decoded.
pub const RULE_MOBILE_PLATFORM: &str = "platform";

/// Builds the mobile-unsupported error envelope.
#[must_use]
pub fn mobile_unsupported(rule: &'static str) -> AppError {
    AppError::new(CODE_MOBILE_UNSUPPORTED, MESSAGE_MOBILE_UNSUPPORTED).with_detail("rule", rule)
}

/// Builds the permission-request failure envelope with a stable rule token.
#[must_use]
pub fn mobile_permission_failed(rule: &'static str) -> AppError {
    AppError::new(
        CODE_MOBILE_PERMISSION_FAILED,
        MESSAGE_MOBILE_PERMISSION_FAILED,
    )
    .with_detail("rule", rule)
}

/// Builds the mobile-controller-unavailable error envelope.
#[must_use]
pub fn mobile_unavailable(rule: &'static str) -> AppError {
    AppError::new(CODE_MOBILE_UNAVAILABLE, MESSAGE_MOBILE_UNAVAILABLE).with_detail("rule", rule)
}

/// Edge insets reserved by the system bars and display cutout, in CSS pixels.
///
/// Android reports these in density-independent pixels (`dp`); desktop and
/// development builds report zeros. The UI applies them as `--swarm-native-inset-*`
/// custom properties and combines them with `env(safe-area-inset-*)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct SafeAreaInsetsDto {
    /// Inset from the top edge (status bar or display cutout).
    pub top: f64,
    /// Inset from the right edge (navigation bar, cutout, or gesture area).
    pub right: f64,
    /// Inset from the bottom edge (navigation bar or gesture area).
    pub bottom: f64,
    /// Inset from the left edge (navigation bar, cutout, or gesture area).
    pub left: f64,
}

/// Color roles for one Android system dynamic-color scheme.
///
/// Each role is a lowercase `#rrggbb` RGB value taken from the platform's
/// Material You system palette and validated by the shell. The camelCase role
/// names match the design-system color-role names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct DynamicColorSchemeDto {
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

/// Android system dynamic-color roles returned by `mobile_dynamic_color`.
///
/// `available` is false on desktop, on Android releases before 14, and when
/// the palette is unavailable or failed validation; the UI keeps the default
/// seed palette in that case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct DynamicColorDto {
    /// Whether both system schemes are present and valid.
    pub available: bool,
    /// Roles for the system light scheme.
    pub light: Option<DynamicColorSchemeDto>,
    /// Roles for the system dark scheme.
    pub dark: Option<DynamicColorSchemeDto>,
}

/// Persisted mobile transfer restriction preferences DTO.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct MobileSettingsDto {
    /// Pause transfers while the active network is metered.
    pub wifi_only: bool,
    /// Pause transfers while discharging below the battery threshold, during
    /// battery saver, or when the battery level is unknown.
    pub battery_aware: bool,
}

/// Converts mobile preferences from their DTO.
#[must_use]
pub const fn mobile_settings_from_dto(dto: MobileSettingsDto) -> MobileSettings {
    MobileSettings {
        wifi_only: dto.wifi_only,
        battery_aware: dto.battery_aware,
    }
}

/// Converts mobile preferences into their wire DTO.
#[must_use]
pub const fn mobile_settings_to_dto(settings: &MobileSettings) -> MobileSettingsDto {
    MobileSettingsDto {
        wifi_only: settings.wifi_only,
        battery_aware: settings.battery_aware,
    }
}

/// Reason active transfers are held back on a mobile device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MobileBlockerDto {
    /// Wi-Fi-only is enabled and the active network is metered.
    WifiOnly,
    /// Battery-aware is enabled and the battery condition disallows traffic.
    Battery,
    /// Free storage is below the low-storage threshold.
    LowStorage,
    /// The system is in Doze (device idle) mode.
    DeviceIdle,
    /// A blocker introduced by a newer core; clients should show a generic
    /// restriction message.
    Other,
}

/// Maps a core transfer blocker into its wire DTO.
#[must_use]
pub const fn blocker_to_dto(blocker: TransferBlocker) -> MobileBlockerDto {
    match blocker {
        TransferBlocker::WifiOnly => MobileBlockerDto::WifiOnly,
        TransferBlocker::Battery => MobileBlockerDto::Battery,
        TransferBlocker::LowStorage => MobileBlockerDto::LowStorage,
        TransferBlocker::DeviceIdle => MobileBlockerDto::DeviceIdle,
        // `TransferBlocker` is non-exhaustive so new policy rules stay
        // forward-compatible on the wire.
        _ => MobileBlockerDto::Other,
    }
}

/// Runtime permission the UI can request on Android.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MobilePermissionDto {
    /// Post notifications (`POST_NOTIFICATIONS`, Android 13+).
    Notifications,
    /// Access the local network (`ACCESS_LOCAL_NETWORK`, Android 17+).
    LocalNetwork,
}

/// State of one runtime permission as reported by Android.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "kebab-case")]
pub enum MobilePermissionStateDto {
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

/// Primary network transport of the active mobile connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum MobileTransportDto {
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

/// Network facts reported to the mobile settings screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobileNetworkDto {
    /// Whether the active network reports internet connectivity.
    pub connected: bool,
    /// Whether the active network is metered.
    pub metered: bool,
    /// Primary transport of the active network.
    pub transport: MobileTransportDto,
}

impl Default for MobileNetworkDto {
    fn default() -> Self {
        Self {
            connected: false,
            metered: false,
            transport: MobileTransportDto::None,
        }
    }
}

/// Battery facts reported to the mobile settings screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobileBatteryDto {
    /// Battery percentage (`0..=100`), or `null` when unknown.
    pub percent: Option<u8>,
    /// Whether the device is charging.
    pub charging: bool,
    /// Whether the system battery saver is enabled.
    pub saver: bool,
    /// Whether the system is in Doze (device idle) mode.
    pub device_idle: bool,
}

/// Storage facts reported to the mobile settings screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobileStorageDto {
    /// Free bytes on the download volume, when known.
    #[specta(type = Option<specta_typescript::Number>)]
    pub available_bytes: Option<u64>,
    /// Whether free storage is below the low-storage threshold or unknown
    /// (the low-storage guard is active).
    pub low: bool,
    /// Free-space threshold below which transfers are held back.
    #[specta(type = specta_typescript::Number)]
    pub threshold_bytes: u64,
}

impl Default for MobileStorageDto {
    fn default() -> Self {
        Self {
            available_bytes: None,
            low: false,
            threshold_bytes: LOW_STORAGE_THRESHOLD_BYTES,
        }
    }
}

/// Runtime permission states reported to the mobile settings screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobilePermissionsDto {
    /// Notification permission state.
    pub notifications: MobilePermissionStateDto,
    /// Local-network permission state.
    pub local_network: MobilePermissionStateDto,
}

impl Default for MobilePermissionsDto {
    fn default() -> Self {
        Self {
            notifications: MobilePermissionStateDto::Unknown,
            local_network: MobilePermissionStateDto::Unknown,
        }
    }
}

/// Foreground-service facts reported to the mobile settings screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobileForegroundDto {
    /// Whether the transfer foreground service is running.
    pub running: bool,
    /// Whether the notification currently offers Resume instead of Pause.
    pub paused: bool,
    /// Last lifecycle action token.
    pub last_action: String,
    /// Whether the system reported that the `dataSync` budget was exhausted.
    pub timed_out: bool,
    /// Last foreground-start failure recorded by the service, empty when none.
    pub last_start_error: String,
}

impl Default for MobileForegroundDto {
    fn default() -> Self {
        Self {
            running: false,
            paused: false,
            last_action: "none".to_owned(),
            timed_out: false,
            last_start_error: String::new(),
        }
    }
}

/// Complete mobile platform status returned by `mobile_status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MobileStatusDto {
    /// Whether the running platform is Android with mobile controls.
    pub supported: bool,
    /// Transfer restrictions currently holding active transfers back.
    pub blockers: Vec<MobileBlockerDto>,
    /// Active network facts.
    pub network: MobileNetworkDto,
    /// Battery facts.
    pub battery: MobileBatteryDto,
    /// Download-volume storage facts.
    pub storage: MobileStorageDto,
    /// Runtime permission states.
    pub permissions: MobilePermissionsDto,
    /// Foreground-service facts.
    pub foreground: MobileForegroundDto,
}

impl MobileStatusDto {
    /// Status reported on platforms without Android mobile controls.
    #[must_use]
    pub fn unsupported() -> Self {
        Self {
            supported: false,
            blockers: Vec::new(),
            network: MobileNetworkDto::default(),
            battery: MobileBatteryDto::default(),
            storage: MobileStorageDto::default(),
            permissions: MobilePermissionsDto::default(),
            foreground: MobileForegroundDto::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use swarm_core::{MobileSettings, TransferBlocker};

    use super::{
        CODE_MOBILE_PERMISSION_FAILED, CODE_MOBILE_UNAVAILABLE, CODE_MOBILE_UNSUPPORTED,
        DynamicColorDto, DynamicColorSchemeDto, MESSAGE_MOBILE_PERMISSION_FAILED,
        MESSAGE_MOBILE_UNAVAILABLE, MESSAGE_MOBILE_UNSUPPORTED, MobileBatteryDto, MobileBlockerDto,
        MobileForegroundDto, MobileNetworkDto, MobilePermissionDto, MobilePermissionStateDto,
        MobilePermissionsDto, MobileSettingsDto, MobileStatusDto, MobileStorageDto,
        MobileTransportDto, blocker_to_dto, mobile_permission_failed, mobile_settings_from_dto,
        mobile_settings_to_dto, mobile_unavailable, mobile_unsupported,
    };

    #[test]
    fn mobile_errors_carry_stable_codes_message_keys_and_rules() {
        let unsupported = mobile_unsupported("not_android");
        assert_eq!(unsupported.code, CODE_MOBILE_UNSUPPORTED);
        assert_eq!(unsupported.message_key, MESSAGE_MOBILE_UNSUPPORTED);
        assert_eq!(
            unsupported.details.get("rule").map(String::as_str),
            Some("not_android")
        );

        let failed = mobile_permission_failed("rejected");
        assert_eq!(failed.code, CODE_MOBILE_PERMISSION_FAILED);
        assert_eq!(failed.message_key, MESSAGE_MOBILE_PERMISSION_FAILED);
        assert_eq!(
            failed.details.get("rule").map(String::as_str),
            Some("rejected")
        );

        let unavailable = mobile_unavailable("controller");
        assert_eq!(unavailable.code, CODE_MOBILE_UNAVAILABLE);
        assert_eq!(unavailable.message_key, MESSAGE_MOBILE_UNAVAILABLE);
        assert_eq!(
            unavailable.details.get("rule").map(String::as_str),
            Some("controller")
        );
    }

    #[test]
    fn dynamic_color_dto_round_trips_camel_case_roles() {
        let scheme = DynamicColorSchemeDto {
            primary: "#aabbcc".to_owned(),
            on_primary: "#000000".to_owned(),
            surface_container_highest: "#112233".to_owned(),
            ..DynamicColorSchemeDto::default()
        };
        let dto = DynamicColorDto {
            available: true,
            light: Some(scheme.clone()),
            dark: Some(scheme),
        };
        let json = serde_json::to_value(&dto).expect("serialize dynamic color");
        assert_eq!(json.get("available"), Some(&json!(true)));
        assert_eq!(
            json.get("light").and_then(|value| value.get("onPrimary")),
            Some(&json!("#000000"))
        );
        assert_eq!(
            json.get("light")
                .and_then(|value| value.get("surfaceContainerHighest")),
            Some(&json!("#112233"))
        );
        assert!(
            json.get("light")
                .and_then(|value| value.get("surface_container_highest"))
                .is_none()
        );
        let parsed: DynamicColorDto =
            serde_json::from_value(json).expect("deserialize dynamic color");
        assert_eq!(parsed, dto);

        let unavailable = DynamicColorDto::default();
        let json = serde_json::to_value(&unavailable).expect("serialize unavailable");
        assert_eq!(json.get("available"), Some(&json!(false)));
        assert_eq!(json.get("light"), Some(&json!(null)));
        assert_eq!(json.get("dark"), Some(&json!(null)));
    }

    #[test]
    fn settings_round_trip_and_serialize_camel_case() {
        let settings = MobileSettings {
            wifi_only: true,
            battery_aware: true,
        };
        let dto = mobile_settings_to_dto(&settings);
        assert_eq!(
            dto,
            MobileSettingsDto {
                wifi_only: true,
                battery_aware: true,
            }
        );
        assert_eq!(mobile_settings_from_dto(dto), settings);
        let json = serde_json::to_value(dto).expect("serialize mobile settings");
        assert_eq!(json.get("wifiOnly"), Some(&json!(true)));
        assert_eq!(json.get("batteryAware"), Some(&json!(true)));
    }

    #[test]
    fn blockers_map_to_stable_snake_case_tokens() {
        assert_eq!(
            blocker_to_dto(TransferBlocker::WifiOnly),
            MobileBlockerDto::WifiOnly
        );
        assert_eq!(
            blocker_to_dto(TransferBlocker::Battery),
            MobileBlockerDto::Battery
        );
        assert_eq!(
            blocker_to_dto(TransferBlocker::LowStorage),
            MobileBlockerDto::LowStorage
        );
        assert_eq!(
            blocker_to_dto(TransferBlocker::DeviceIdle),
            MobileBlockerDto::DeviceIdle
        );
        assert_eq!(
            serde_json::to_value(MobileBlockerDto::WifiOnly).expect("serialize blocker"),
            "wifi_only"
        );
        assert_eq!(
            serde_json::to_value(MobileBlockerDto::LowStorage).expect("serialize blocker"),
            "low_storage"
        );
        assert_eq!(
            serde_json::to_value(MobileBlockerDto::DeviceIdle).expect("serialize blocker"),
            "device_idle"
        );
    }

    #[test]
    fn permission_and_transport_tokens_match_the_native_plugin() {
        assert_eq!(
            serde_json::to_value(MobilePermissionStateDto::PromptWithRationale)
                .expect("serialize permission state"),
            "prompt-with-rationale"
        );
        assert_eq!(
            serde_json::to_value(MobileTransportDto::Wifi).expect("serialize transport"),
            "wifi"
        );
        assert_eq!(
            serde_json::to_value(MobilePermissionDto::LocalNetwork).expect("serialize permission"),
            "local_network"
        );
    }

    #[test]
    fn unsupported_status_is_benign_and_serializes_expected_shape() {
        let status = MobileStatusDto::unsupported();
        assert!(!status.supported);
        assert_eq!(status.blockers, Vec::new());
        assert_eq!(
            status.storage.threshold_bytes,
            swarm_core::LOW_STORAGE_THRESHOLD_BYTES
        );
        let json = serde_json::to_value(&status).expect("serialize mobile status");
        assert_eq!(json.get("supported"), Some(&json!(false)));
        assert_eq!(
            json.get("network").and_then(|value| value.get("transport")),
            Some(&json!("none"))
        );
        assert_eq!(
            json.get("permissions")
                .and_then(|value| value.get("notifications")),
            Some(&json!("unknown"))
        );
        assert_eq!(
            json.get("foreground")
                .and_then(|value| value.get("lastAction")),
            Some(&json!("none"))
        );
    }

    #[test]
    fn status_round_trips_with_all_sections() {
        let status = MobileStatusDto {
            supported: true,
            blockers: vec![MobileBlockerDto::Battery],
            network: MobileNetworkDto {
                connected: true,
                metered: true,
                transport: MobileTransportDto::Cellular,
            },
            battery: MobileBatteryDto {
                percent: Some(42),
                charging: false,
                saver: true,
                device_idle: true,
            },
            storage: MobileStorageDto {
                available_bytes: Some(1_000),
                low: true,
                threshold_bytes: 2_000,
            },
            permissions: MobilePermissionsDto {
                notifications: MobilePermissionStateDto::Denied,
                local_network: MobilePermissionStateDto::Granted,
            },
            foreground: MobileForegroundDto {
                running: true,
                paused: true,
                last_action: "pause".to_owned(),
                timed_out: false,
                last_start_error: String::new(),
            },
        };
        let json = serde_json::to_value(&status).expect("serialize mobile status");
        assert_eq!(
            json.get("battery").and_then(|value| value.get("percent")),
            Some(&json!(42))
        );
        assert_eq!(
            json.get("battery")
                .and_then(|value| value.get("deviceIdle")),
            Some(&json!(true))
        );
        assert_eq!(
            json.get("storage").and_then(|value| value.get("low")),
            Some(&json!(true))
        );
        assert_eq!(
            json.get("permissions")
                .and_then(|value| value.get("localNetwork")),
            Some(&json!("granted"))
        );
        assert_eq!(
            json.get("foreground").and_then(|value| value.get("paused")),
            Some(&json!(true))
        );
        let parsed: MobileStatusDto =
            serde_json::from_value(json).expect("deserialize mobile status");
        assert_eq!(parsed, status);
    }
}
