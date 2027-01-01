//! Mobile transfer gate policy: Wi-Fi-only, battery-aware, low-storage and Doze.
//!
//! The policy is pure so every rule is deterministic and testable without an
//! engine. The shell supplies platform facts (network metering, charging
//! state, battery saver, free storage) through
//! [`crate::Core::set_transfer_conditions`]; the core owns the decision and
//! pauses active transfers whenever a blocker applies.

use serde::{Deserialize, Serialize};
use swarm_domain::{Bytes, Rate};

/// Minimum free storage below which transfers are held back to protect the
/// device from running out of space.
pub const LOW_STORAGE_THRESHOLD_BYTES: u64 = 256 * 1024 * 1024;

/// Lowest battery percentage that allows transfers while discharging and with
/// battery saver off.
pub const BATTERY_AWARE_MIN_PERCENT: u8 = 20;

/// Persisted mobile transfer preferences (`settings.mobile.v1`).
///
/// Both toggles default off so the app transfers only on explicit user intent
/// until the user opts into metered-network or battery restrictions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct MobileSettings {
    /// Pause transfers while the active network is metered.
    pub wifi_only: bool,
    /// Pause transfers while discharging below the battery threshold, during
    /// battery saver, or when the battery level is unknown.
    pub battery_aware: bool,
}

impl MobileSettings {
    /// Mobile settings never hold invalid values; present for a uniform
    /// settings validation surface.
    pub const fn validate(&self) -> Result<(), crate::CoreError> {
        Ok(())
    }
}

/// Reason a transfer gate is holding active transfers back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum TransferBlocker {
    /// The user enabled Wi-Fi-only and the active network is metered.
    WifiOnly,
    /// The user enabled battery-aware transfers and the battery condition
    /// does not allow traffic.
    Battery,
    /// Free storage is below [`LOW_STORAGE_THRESHOLD_BYTES`].
    LowStorage,
    /// The system is in Doze (device idle) mode and defers network traffic.
    DeviceIdle,
}

impl TransferBlocker {
    /// Stable token used in logs and wire payloads.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WifiOnly => "wifi_only",
            Self::Battery => "battery",
            Self::LowStorage => "low_storage",
            Self::DeviceIdle => "device_idle",
        }
    }
}

/// Platform facts evaluated by the transfer gate.
///
/// The default is deliberately fail-closed: metered network, not charging, no
/// known battery percentage, and no known free space (which engages the
/// low-storage guard), so before the platform reports facts no mobile
/// restriction can be bypassed.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MobileConditions {
    /// Whether the active network is metered.
    pub metered: bool,
    /// Whether the device is charging.
    pub charging: bool,
    /// Battery percentage (`0..=100`), or `None` when unknown.
    pub battery_percent: Option<u8>,
    /// Whether the system battery saver is enabled.
    pub battery_saver: bool,
    /// Free bytes on the download volume, or `None` when unknown.
    pub available_storage_bytes: Option<u64>,
    /// Whether the system is in Doze (device idle) mode.
    pub device_idle: bool,
}

impl Default for MobileConditions {
    fn default() -> Self {
        Self {
            metered: true,
            charging: false,
            battery_percent: None,
            battery_saver: false,
            available_storage_bytes: None,
            device_idle: false,
        }
    }
}

impl MobileConditions {
    /// Platform facts for non-mobile targets where mobile restrictions do not
    /// apply: the active network is not metered and no battery or storage
    /// constraint holds transfers back.
    #[must_use]
    pub const fn unrestricted() -> Self {
        Self {
            metered: false,
            charging: true,
            battery_percent: Some(100),
            battery_saver: false,
            available_storage_bytes: Some(u64::MAX),
            device_idle: false,
        }
    }

    /// Clamps a reported battery percentage into `0..=100`.
    #[must_use]
    pub fn normalize_battery_percent(raw: i32) -> Option<u8> {
        if raw < 0 {
            return None;
        }
        u8::try_from(raw.min(100)).ok()
    }
}

/// Evaluates every configured mobile restriction against current conditions.
///
/// Low storage (including unknown free space, which fails closed) and Doze
/// always apply, even when the user disabled the mobile toggles: writing past
/// a nearly full volume risks data loss, and the system defers network traffic
/// and ignores wake locks while the device is idle.
#[must_use]
pub fn transfer_blockers(
    settings: &MobileSettings,
    conditions: &MobileConditions,
) -> Vec<TransferBlocker> {
    let mut blockers = Vec::new();
    if settings.wifi_only && conditions.metered {
        blockers.push(TransferBlocker::WifiOnly);
    }
    if settings.battery_aware && !battery_allows_transfer(conditions) {
        blockers.push(TransferBlocker::Battery);
    }
    if conditions
        .available_storage_bytes
        .is_none_or(|available| available < LOW_STORAGE_THRESHOLD_BYTES)
    {
        blockers.push(TransferBlocker::LowStorage);
    }
    if conditions.device_idle {
        blockers.push(TransferBlocker::DeviceIdle);
    }
    blockers
}

fn battery_allows_transfer(conditions: &MobileConditions) -> bool {
    if conditions.charging {
        return true;
    }
    if conditions.battery_saver {
        return false;
    }
    conditions
        .battery_percent
        .is_some_and(|percent| percent >= BATTERY_AWARE_MIN_PERCENT)
}

/// Free bytes below the low-storage threshold, saturating at zero.
#[must_use]
pub fn storage_deficit(available_bytes: u64) -> Bytes {
    Bytes::new(LOW_STORAGE_THRESHOLD_BYTES.saturating_sub(available_bytes))
}

/// Aggregate transfer work used by the mobile shell to decide whether the
/// foreground service is needed and what the notification shows.
///
/// [`Self::desired_active`] counts torrents the user wants active that have
/// not failed or reached a seeding goal, regardless of a currently engaged
/// transfer gate. The visible counters follow the core-visible states: while
/// a gate is engaged every torrent reports [`swarm_domain::TorrentState::Paused`],
/// so the shell tells "user paused" from "gate paused" by comparing the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TransferWork {
    /// Torrents the user wants active (not failed and not goal-complete).
    pub desired_active: u64,
    /// Torrents currently downloading.
    pub downloading: u64,
    /// Torrents currently seeding.
    pub seeding: u64,
    /// Torrents waiting for a queue slot.
    pub queued: u64,
    /// Torrents currently paused (user pause or active transfer gate).
    pub paused: u64,
    /// Aggregate download speed.
    pub download_bps: Rate,
    /// Aggregate upload speed.
    pub upload_bps: Rate,
}

#[cfg(test)]
mod tests {
    use super::{
        BATTERY_AWARE_MIN_PERCENT, LOW_STORAGE_THRESHOLD_BYTES, MobileConditions, MobileSettings,
        TransferBlocker, storage_deficit, transfer_blockers,
    };

    fn rules(wifi_only: bool, battery_aware: bool) -> MobileSettings {
        MobileSettings {
            wifi_only,
            battery_aware,
        }
    }

    #[test]
    fn default_conditions_fail_closed_including_unknown_storage() {
        let conditions = MobileConditions::default();
        assert!(conditions.metered);
        assert!(!conditions.charging);
        assert!(!conditions.device_idle);
        assert_eq!(conditions.battery_percent, None);
        assert_eq!(conditions.available_storage_bytes, None);
        assert_eq!(
            transfer_blockers(&rules(true, false), &conditions),
            vec![TransferBlocker::WifiOnly, TransferBlocker::LowStorage]
        );
        assert_eq!(
            transfer_blockers(&rules(false, true), &conditions),
            vec![TransferBlocker::Battery, TransferBlocker::LowStorage]
        );
        assert_eq!(
            transfer_blockers(&rules(true, true), &conditions),
            vec![
                TransferBlocker::WifiOnly,
                TransferBlocker::Battery,
                TransferBlocker::LowStorage
            ]
        );
    }

    #[test]
    fn unrestricted_conditions_never_block_even_both_restrictions() {
        let conditions = MobileConditions::unrestricted();
        assert_eq!(conditions.available_storage_bytes, Some(u64::MAX));
        assert_eq!(
            transfer_blockers(&rules(true, true), &conditions),
            Vec::new()
        );
    }

    #[test]
    fn unrestricted_settings_allow_metered_and_low_battery_with_known_storage() {
        let conditions = MobileConditions {
            metered: true,
            charging: false,
            battery_percent: Some(5),
            battery_saver: true,
            available_storage_bytes: Some(LOW_STORAGE_THRESHOLD_BYTES),
            device_idle: false,
        };
        assert_eq!(
            transfer_blockers(&rules(false, false), &conditions),
            Vec::new()
        );
    }

    #[test]
    fn unknown_storage_fails_closed_even_with_settings_off() {
        let conditions = MobileConditions::default();
        assert_eq!(
            transfer_blockers(&rules(false, false), &conditions),
            vec![TransferBlocker::LowStorage]
        );
        assert_eq!(
            transfer_blockers(&rules(true, true), &conditions),
            vec![
                TransferBlocker::WifiOnly,
                TransferBlocker::Battery,
                TransferBlocker::LowStorage
            ]
        );
    }

    #[test]
    fn wifi_only_blocks_only_metered_networks() {
        let settings = rules(true, false);
        let unmetered = MobileConditions {
            metered: false,
            available_storage_bytes: Some(LOW_STORAGE_THRESHOLD_BYTES),
            ..MobileConditions::default()
        };
        assert_eq!(transfer_blockers(&settings, &unmetered), Vec::new());
        let metered = MobileConditions {
            metered: true,
            ..unmetered
        };
        assert_eq!(
            transfer_blockers(&settings, &metered),
            vec![TransferBlocker::WifiOnly]
        );
    }

    #[test]
    fn battery_policy_threshold_saver_and_charging() {
        let settings = rules(false, true);
        let mut conditions = MobileConditions {
            metered: false,
            charging: false,
            battery_percent: Some(BATTERY_AWARE_MIN_PERCENT - 1),
            battery_saver: false,
            available_storage_bytes: Some(LOW_STORAGE_THRESHOLD_BYTES),
            device_idle: false,
        };
        assert_eq!(
            transfer_blockers(&settings, &conditions),
            vec![TransferBlocker::Battery]
        );
        conditions.battery_percent = Some(BATTERY_AWARE_MIN_PERCENT);
        assert_eq!(transfer_blockers(&settings, &conditions), Vec::new());
        conditions.battery_percent = Some(100);
        conditions.battery_saver = true;
        assert_eq!(
            transfer_blockers(&settings, &conditions),
            vec![TransferBlocker::Battery]
        );
        conditions.battery_percent = Some(3);
        conditions.charging = true;
        assert_eq!(transfer_blockers(&settings, &conditions), Vec::new());
        conditions.battery_percent = None;
        conditions.charging = false;
        assert_eq!(
            transfer_blockers(&settings, &conditions),
            vec![TransferBlocker::Battery]
        );
    }

    #[test]
    fn low_storage_always_blocks_below_threshold_or_when_unknown() {
        let settings = rules(false, false);
        let mut conditions = MobileConditions {
            metered: false,
            available_storage_bytes: Some(LOW_STORAGE_THRESHOLD_BYTES),
            ..MobileConditions::default()
        };
        assert_eq!(transfer_blockers(&settings, &conditions), Vec::new());
        conditions.available_storage_bytes = Some(LOW_STORAGE_THRESHOLD_BYTES - 1);
        assert_eq!(
            transfer_blockers(&settings, &conditions),
            vec![TransferBlocker::LowStorage]
        );
        conditions.available_storage_bytes = None;
        assert_eq!(
            transfer_blockers(&settings, &conditions),
            vec![TransferBlocker::LowStorage]
        );
        assert_eq!(storage_deficit(0).get(), LOW_STORAGE_THRESHOLD_BYTES);
        assert_eq!(storage_deficit(LOW_STORAGE_THRESHOLD_BYTES - 10).get(), 10);
        assert_eq!(storage_deficit(LOW_STORAGE_THRESHOLD_BYTES).get(), 0);
    }

    #[test]
    fn device_idle_always_blocks_and_is_reported_after_other_blockers() {
        let mut conditions = MobileConditions {
            metered: true,
            charging: false,
            battery_percent: Some(10),
            battery_saver: false,
            available_storage_bytes: Some(LOW_STORAGE_THRESHOLD_BYTES * 2),
            device_idle: true,
        };
        assert_eq!(
            transfer_blockers(&rules(false, false), &conditions),
            vec![TransferBlocker::DeviceIdle]
        );
        assert_eq!(
            transfer_blockers(&rules(true, true), &conditions),
            vec![
                TransferBlocker::WifiOnly,
                TransferBlocker::Battery,
                TransferBlocker::DeviceIdle
            ]
        );
        conditions.available_storage_bytes = Some(LOW_STORAGE_THRESHOLD_BYTES - 1);
        assert_eq!(
            transfer_blockers(&rules(false, false), &conditions),
            vec![TransferBlocker::LowStorage, TransferBlocker::DeviceIdle]
        );
        conditions.device_idle = false;
        assert_eq!(
            transfer_blockers(&rules(false, false), &conditions),
            vec![TransferBlocker::LowStorage]
        );
        assert!(!MobileConditions::default().device_idle);
        assert!(!MobileConditions::unrestricted().device_idle);
    }

    #[test]
    fn battery_percent_normalization_clamps_and_rejects_negative() {
        assert_eq!(MobileConditions::normalize_battery_percent(-1), None);
        assert_eq!(MobileConditions::normalize_battery_percent(0), Some(0));
        assert_eq!(MobileConditions::normalize_battery_percent(57), Some(57));
        assert_eq!(MobileConditions::normalize_battery_percent(255), Some(100));
        assert_eq!(MobileConditions::normalize_battery_percent(300), Some(100));
    }

    #[test]
    fn blocker_tokens_are_stable() {
        assert_eq!(TransferBlocker::WifiOnly.as_str(), "wifi_only");
        assert_eq!(TransferBlocker::Battery.as_str(), "battery");
        assert_eq!(TransferBlocker::LowStorage.as_str(), "low_storage");
        assert_eq!(TransferBlocker::DeviceIdle.as_str(), "device_idle");
    }
}
