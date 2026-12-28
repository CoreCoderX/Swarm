//! Weekly alternate-speed schedule.
//!
//! [`SpeedSchedule`] is evaluated against an injected [`LocalTime`](crate::clock::LocalTime)
//! so tests never depend on the machine timezone. Windows may cross midnight;
//! a window starting and ending on the same minute covers the whole selected
//! day.

use serde::{Deserialize, Serialize};

use crate::clock::{LocalTime, Weekday};
use crate::error::CoreError;

/// Minutes in one day.
pub const MINUTES_PER_DAY: u16 = 1_440;

/// Bitmask of days of the week, Monday = bit 0 through Sunday = bit 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct DaySet(u8);

impl DaySet {
    /// No days selected.
    pub const NONE: Self = Self(0);
    /// Monday through Friday.
    pub const WEEKDAYS: Self = Self(0b0001_1111);
    /// Saturday and Sunday.
    pub const WEEKEND: Self = Self(0b0110_0000);
    /// Every day of the week.
    pub const EVERY_DAY: Self = Self(0b0111_1111);

    /// Creates a day set from raw bits, rejecting bits outside Monday..Sunday.
    pub fn from_bits(bits: u8) -> Result<Self, CoreError> {
        if bits & !Self::EVERY_DAY.0 != 0 {
            return Err(CoreError::InvalidInput {
                field: "days",
                rule: "invalid",
            });
        }
        Ok(Self(bits))
    }

    /// Creates a day set containing the given days.
    #[must_use]
    pub fn from_days(days: &[Weekday]) -> Self {
        let mut set = Self::NONE;
        for day in days {
            set.insert(*day);
        }
        set
    }

    /// Returns the raw bitmask.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns `true` when no day is selected.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when `day` is selected.
    #[must_use]
    pub const fn contains(self, day: Weekday) -> bool {
        self.0 & (1u8 << day.index()) != 0
    }

    /// Adds `day` to the set.
    pub fn insert(&mut self, day: Weekday) {
        self.0 |= 1u8 << day.index();
    }

    /// Removes `day` from the set.
    pub fn remove(&mut self, day: Weekday) {
        self.0 &= !(1u8 << day.index());
    }
}

impl TryFrom<u8> for DaySet {
    type Error = CoreError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::from_bits(value)
    }
}

impl From<DaySet> for u8 {
    fn from(value: DaySet) -> Self {
        value.0
    }
}

/// Weekly alternate-speed schedule in local time.
///
/// The window is half-open: it starts at `start_minute` and ends at
/// `end_minute`. When `start_minute > end_minute` the window crosses midnight
/// and continues into the next day; the next day does not need to be selected
/// for the continuation to apply. When `start_minute == end_minute` the window
/// covers the whole selected day (24 hours).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct SpeedSchedule {
    /// Whether the schedule is active.
    pub enabled: bool,
    /// Days on which an alternate-speed window starts.
    pub days: DaySet,
    /// Window start in minutes since local midnight.
    pub start_minute: u16,
    /// Window end in minutes since local midnight.
    pub end_minute: u16,
}

impl Default for SpeedSchedule {
    fn default() -> Self {
        Self {
            enabled: false,
            days: DaySet::EVERY_DAY,
            start_minute: 60,
            end_minute: 480,
        }
    }
}

impl SpeedSchedule {
    /// Validates the minute range and requires at least one day when enabled.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.start_minute >= MINUTES_PER_DAY {
            return Err(CoreError::InvalidInput {
                field: "start_minute",
                rule: "out_of_range",
            });
        }
        if self.end_minute >= MINUTES_PER_DAY {
            return Err(CoreError::InvalidInput {
                field: "end_minute",
                rule: "out_of_range",
            });
        }
        if self.enabled && self.days.is_empty() {
            return Err(CoreError::InvalidInput {
                field: "days",
                rule: "empty",
            });
        }
        Ok(())
    }

    /// Returns `true` when alternate speed limits apply at `local`.
    #[must_use]
    pub fn is_alt_active(&self, local: LocalTime) -> bool {
        if !self.enabled || self.days.is_empty() {
            return false;
        }
        let minute = local.minute_of_day();
        if self.start_minute == self.end_minute {
            return self.days.contains(local.weekday());
        }
        if self.start_minute < self.end_minute {
            return self.days.contains(local.weekday())
                && minute >= self.start_minute
                && minute < self.end_minute;
        }
        let starts_today = self.days.contains(local.weekday()) && minute >= self.start_minute;
        let continues_from_yesterday =
            self.days.contains(local.weekday().previous()) && minute < self.end_minute;
        starts_today || continues_from_yesterday
    }
}

#[cfg(test)]
mod tests {
    use super::{DaySet, MINUTES_PER_DAY, SpeedSchedule};
    use crate::clock::{LocalTime, Weekday};
    use crate::error::CoreError;

    fn at(weekday: Weekday, hour: u8, minute: u8) -> LocalTime {
        LocalTime::new(weekday, hour, minute).expect("valid local time")
    }

    fn schedule(start: u16, end: u16, days: DaySet) -> SpeedSchedule {
        SpeedSchedule {
            enabled: true,
            days,
            start_minute: start,
            end_minute: end,
        }
    }

    #[test]
    fn day_set_bits_validate_and_serde_round_trips() {
        assert_eq!(DaySet::try_from(0x7F).map(DaySet::bits), Ok(0x7F));
        assert_eq!(
            DaySet::try_from(0x80),
            Err(CoreError::InvalidInput {
                field: "days",
                rule: "invalid"
            })
        );
        let set = DaySet::from_days(&[Weekday::Monday, Weekday::Sunday]);
        assert!(set.contains(Weekday::Monday));
        assert!(!set.contains(Weekday::Tuesday));
        assert!(set.contains(Weekday::Sunday));
        let mut mutable = set;
        mutable.remove(Weekday::Monday);
        mutable.insert(Weekday::Friday);
        assert!(!mutable.contains(Weekday::Monday));
        assert!(mutable.contains(Weekday::Friday));
        assert_eq!(DaySet::WEEKDAYS.bits(), 0b0001_1111);
        assert_eq!(DaySet::WEEKEND.bits(), 0b0110_0000);
        assert!(DaySet::NONE.is_empty());
        let json = serde_json::to_string(&DaySet::WEEKEND).expect("serialize days");
        assert_eq!(json, "96");
        let parsed: DaySet = serde_json::from_str("31").expect("deserialize days");
        assert_eq!(parsed, DaySet::WEEKDAYS);
        assert!(serde_json::from_str::<DaySet>("128").is_err());
    }

    #[test]
    fn validates_minutes_and_enabled_days() {
        assert!(SpeedSchedule::default().validate().is_ok());
        let mut bad = SpeedSchedule {
            start_minute: MINUTES_PER_DAY,
            ..SpeedSchedule::default()
        };
        assert!(bad.validate().is_err());
        bad.start_minute = 0;
        bad.end_minute = MINUTES_PER_DAY;
        assert!(bad.validate().is_err());
        bad.end_minute = 60;
        bad.enabled = true;
        bad.days = DaySet::NONE;
        assert_eq!(
            bad.validate(),
            Err(CoreError::InvalidInput {
                field: "days",
                rule: "empty"
            })
        );
        bad.enabled = false;
        assert!(bad.validate().is_ok());
        assert!(!bad.is_alt_active(at(Weekday::Monday, 12, 0)));
    }

    #[test]
    fn same_day_window_is_half_open_and_respects_selected_days() {
        let window = schedule(8 * 60, 18 * 60, DaySet::from_days(&[Weekday::Friday]));
        assert!(!window.is_alt_active(at(Weekday::Friday, 7, 59)));
        assert!(window.is_alt_active(at(Weekday::Friday, 8, 0)));
        assert!(window.is_alt_active(at(Weekday::Friday, 17, 59)));
        assert!(!window.is_alt_active(at(Weekday::Friday, 18, 0)));
        assert!(!window.is_alt_active(at(Weekday::Thursday, 12, 0)));
        assert!(!window.is_alt_active(at(Weekday::Saturday, 12, 0)));
    }

    #[test]
    fn window_crossing_midnight_continues_into_the_next_day() {
        let window = schedule(22 * 60, 6 * 60, DaySet::from_days(&[Weekday::Friday]));
        assert!(!window.is_alt_active(at(Weekday::Friday, 21, 59)));
        assert!(window.is_alt_active(at(Weekday::Friday, 22, 0)));
        assert!(window.is_alt_active(at(Weekday::Friday, 23, 59)));
        assert!(window.is_alt_active(at(Weekday::Saturday, 0, 0)));
        assert!(window.is_alt_active(at(Weekday::Saturday, 5, 59)));
        assert!(!window.is_alt_active(at(Weekday::Saturday, 6, 0)));
        assert!(!window.is_alt_active(at(Weekday::Saturday, 22, 0)));
        assert!(!window.is_alt_active(at(Weekday::Sunday, 5, 0)));
    }

    #[test]
    fn full_day_window_covers_selected_days_including_monday_from_sunday_wrap() {
        let window = schedule(0, 0, DaySet::from_days(&[Weekday::Sunday, Weekday::Monday]));
        assert!(window.is_alt_active(at(Weekday::Sunday, 0, 0)));
        assert!(window.is_alt_active(at(Weekday::Sunday, 23, 59)));
        assert!(window.is_alt_active(at(Weekday::Monday, 12, 0)));
        assert!(!window.is_alt_active(at(Weekday::Tuesday, 0, 0)));
        // Sunday-start window crossing Monday midnight wraps from Sunday.
        let wrapped = schedule(23 * 60, 60, DaySet::from_days(&[Weekday::Sunday]));
        assert!(wrapped.is_alt_active(at(Weekday::Sunday, 23, 30)));
        assert!(wrapped.is_alt_active(at(Weekday::Monday, 0, 30)));
        assert!(!wrapped.is_alt_active(at(Weekday::Monday, 1, 0)));
    }

    #[test]
    fn schedule_serde_uses_camel_case_and_rejects_unknown_fields() {
        let schedule = SpeedSchedule {
            enabled: true,
            days: DaySet::WEEKDAYS,
            start_minute: 60,
            end_minute: 300,
        };
        let json = serde_json::to_string(&schedule).expect("serialize schedule");
        assert_eq!(
            json,
            r#"{"enabled":true,"days":31,"startMinute":60,"endMinute":300}"#
        );
        let parsed: SpeedSchedule = serde_json::from_str(&json).expect("deserialize schedule");
        assert_eq!(parsed, schedule);
        assert!(serde_json::from_str::<SpeedSchedule>(r#"{"unknown":1}"#).is_err());
        let defaulted: SpeedSchedule =
            serde_json::from_str(r#"{"enabled":true}"#).expect("defaults fill missing fields");
        assert!(defaulted.enabled);
        assert_eq!(defaulted.days, DaySet::EVERY_DAY);
    }
}
