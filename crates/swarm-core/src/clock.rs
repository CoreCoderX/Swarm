//! Injectable clocks for deterministic core services.
//!
//! All time-dependent logic in `swarm-core` reads the current epoch time and
//! local wall clock through the [`Clock`] trait. Tests substitute
//! [`ManualClock`] (available with the `testing` feature or in unit tests) and
//! advance it explicitly, so scheduling, seeding timers, and event coalescing
//! never depend on wall-clock speed.

#[cfg(any(test, feature = "testing"))]
use std::sync::Mutex;
#[cfg(any(test, feature = "testing"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::CoreError;

/// Day of the week in the user's local time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weekday {
    /// Monday.
    Monday,
    /// Tuesday.
    Tuesday,
    /// Wednesday.
    Wednesday,
    /// Thursday.
    Thursday,
    /// Friday.
    Friday,
    /// Saturday.
    Saturday,
    /// Sunday.
    Sunday,
}

impl Weekday {
    /// Returns the zero-based day index, Monday = 0 through Sunday = 6.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Monday => 0,
            Self::Tuesday => 1,
            Self::Wednesday => 2,
            Self::Thursday => 3,
            Self::Friday => 4,
            Self::Saturday => 5,
            Self::Sunday => 6,
        }
    }

    /// Returns the preceding day of the week.
    #[must_use]
    pub const fn previous(self) -> Self {
        match self {
            Self::Monday => Self::Sunday,
            Self::Tuesday => Self::Monday,
            Self::Wednesday => Self::Tuesday,
            Self::Thursday => Self::Wednesday,
            Self::Friday => Self::Thursday,
            Self::Saturday => Self::Friday,
            Self::Sunday => Self::Saturday,
        }
    }

    /// Returns every day of the week in Monday-to-Sunday order.
    #[must_use]
    pub const fn all() -> [Self; 7] {
        [
            Self::Monday,
            Self::Tuesday,
            Self::Wednesday,
            Self::Thursday,
            Self::Friday,
            Self::Saturday,
            Self::Sunday,
        ]
    }
}

/// Local wall-clock time at minute precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalTime {
    weekday: Weekday,
    hour: u8,
    minute: u8,
}

impl LocalTime {
    /// Creates a local time from a weekday and hour/minute components.
    ///
    /// `hour` must be in `0..24` and `minute` in `0..60`.
    pub fn new(weekday: Weekday, hour: u8, minute: u8) -> Result<Self, CoreError> {
        if hour >= 24 {
            return Err(CoreError::InvalidInput {
                field: "hour",
                rule: "out_of_range",
            });
        }
        if minute >= 60 {
            return Err(CoreError::InvalidInput {
                field: "minute",
                rule: "out_of_range",
            });
        }
        Ok(Self {
            weekday,
            hour,
            minute,
        })
    }

    /// Weekday of this local time.
    #[must_use]
    pub const fn weekday(self) -> Weekday {
        self.weekday
    }

    /// Hour of day (`0..24`).
    #[must_use]
    pub const fn hour(self) -> u8 {
        self.hour
    }

    /// Minute of hour (`0..60`).
    #[must_use]
    pub const fn minute(self) -> u8 {
        self.minute
    }

    /// Minutes elapsed since local midnight (`0..1440`).
    #[must_use]
    pub fn minute_of_day(self) -> u16 {
        u16::from(self.hour) * 60 + u16::from(self.minute)
    }
}

/// Source of epoch time and local wall-clock time for core services.
///
/// Implementations must be cheap, lock-free or nearly so, and safe to call
/// from any task. Production code uses [`SystemClock`]; tests use
/// [`ManualClock`].
pub trait Clock: Send + Sync {
    /// Milliseconds since the Unix epoch (UTC), used for persistence
    /// timestamps and event envelopes.
    fn now_ms(&self) -> u64;

    /// Current local wall-clock time, used by speed schedules.
    fn local_time(&self) -> LocalTime;
}

/// Wall-clock implementation backed by the operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl SystemClock {
    /// Creates a system clock.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| {
                u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
            })
    }

    fn local_time(&self) -> LocalTime {
        let now = SystemTime::now();
        let Ok(timestamp) = jiff::Timestamp::try_from(now) else {
            return fallback_local_time();
        };
        let zoned = timestamp.to_zoned(jiff::tz::TimeZone::system());
        let weekday = match zoned.weekday() {
            jiff::civil::Weekday::Monday => Weekday::Monday,
            jiff::civil::Weekday::Tuesday => Weekday::Tuesday,
            jiff::civil::Weekday::Wednesday => Weekday::Wednesday,
            jiff::civil::Weekday::Thursday => Weekday::Thursday,
            jiff::civil::Weekday::Friday => Weekday::Friday,
            jiff::civil::Weekday::Saturday => Weekday::Saturday,
            jiff::civil::Weekday::Sunday => Weekday::Sunday,
        };
        let hour = u8::try_from(zoned.hour()).unwrap_or(0);
        let minute = u8::try_from(zoned.minute()).unwrap_or(0);
        LocalTime::new(weekday, hour, minute).unwrap_or_else(|_| fallback_local_time())
    }
}

fn fallback_local_time() -> LocalTime {
    LocalTime {
        weekday: Weekday::Monday,
        hour: 0,
        minute: 0,
    }
}

/// Deterministic clock whose time only moves when a caller moves it.
///
/// Epoch time and local time are set independently: advancing the epoch does
/// not implicitly advance the local wall clock (tests set both explicitly so
/// they do not depend on timezone or date arithmetic).
#[cfg(any(test, feature = "testing"))]
#[derive(Debug)]
pub struct ManualClock {
    now_ms: AtomicU64,
    local: Mutex<LocalTime>,
}

#[cfg(any(test, feature = "testing"))]
impl ManualClock {
    /// Creates a manual clock at `now_ms` with an explicit local time.
    #[must_use]
    pub fn new(now_ms: u64, local: LocalTime) -> Self {
        Self {
            now_ms: AtomicU64::new(now_ms),
            local: Mutex::new(local),
        }
    }

    /// Sets the epoch time in milliseconds.
    pub fn set_ms(&self, now_ms: u64) {
        self.now_ms.store(now_ms, Ordering::SeqCst);
    }

    /// Advances the epoch time by `delta_ms`, saturating at [`u64::MAX`].
    pub fn advance_ms(&self, delta_ms: u64) {
        let mut current = self.now_ms.load(Ordering::SeqCst);
        loop {
            let next = current.saturating_add(delta_ms);
            match self
                .now_ms
                .compare_exchange(current, next, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return,
                Err(actual) => current = actual,
            }
        }
    }

    /// Sets the local wall-clock time.
    pub fn set_local_time(&self, local: LocalTime) {
        let mut guard = self
            .local
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = local;
    }
}

#[cfg(any(test, feature = "testing"))]
impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }

    fn local_time(&self) -> LocalTime {
        let guard = self
            .local
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard
    }
}

#[cfg(test)]
mod tests {
    use super::{Clock, LocalTime, ManualClock, SystemClock, Weekday};

    #[test]
    fn local_time_validates_components_and_computes_minute_of_day() {
        let time = LocalTime::new(Weekday::Wednesday, 13, 45).expect("valid local time");
        assert_eq!(time.minute_of_day(), 13 * 60 + 45);
        assert_eq!(time.weekday(), Weekday::Wednesday);
        assert!(LocalTime::new(Weekday::Monday, 24, 0).is_err());
        assert!(LocalTime::new(Weekday::Monday, 0, 60).is_err());
        assert_eq!(Weekday::Monday.previous(), Weekday::Sunday);
        assert_eq!(Weekday::Sunday.index(), 6);
    }

    #[test]
    fn manual_clock_moves_only_when_advanced() {
        let local = LocalTime::new(Weekday::Monday, 9, 0).expect("valid local");
        let clock = ManualClock::new(1_000, local);
        assert_eq!(clock.now_ms(), 1_000);
        clock.advance_ms(250);
        assert_eq!(clock.now_ms(), 1_250);
        assert_eq!(clock.local_time(), local);
        clock.set_ms(0);
        assert_eq!(clock.now_ms(), 0);
        clock.advance_ms(1);
        assert_eq!(clock.now_ms(), 1);
        let next = LocalTime::new(Weekday::Friday, 22, 30).expect("valid local");
        clock.set_local_time(next);
        assert_eq!(clock.local_time(), next);
        clock.advance_ms(u64::MAX);
        assert_eq!(clock.now_ms(), u64::MAX);
    }

    #[test]
    fn system_clock_reports_valid_epoch_and_local_time() {
        let clock = SystemClock::new();
        assert!(clock.now_ms() > 0);
        let local = clock.local_time();
        assert!(local.hour() < 24);
        assert!(local.minute() < 60);
    }
}
