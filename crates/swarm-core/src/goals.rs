//! Seeding goals (ratio and seeded time) and the seeded-time accumulator.
//!
//! Goals are evaluated against engine statistics and elapsed seeded time
//! measured with the injected clock. When either configured limit is reached,
//! the caller pauses the torrent or removes it from management without
//! deleting downloaded files, according to [`SeedGoalAction`].

use serde::{Deserialize, Serialize};
use swarm_domain::Ratio;

use crate::error::CoreError;

/// Inclusive maximum seed-time goal in minutes (ten years of 366 days).
pub const MAX_SEED_MINUTES: u32 = 10 * 366 * 24 * 60;

/// What happens when a seeding goal is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SeedGoalAction {
    /// Pause the torrent, keeping it in the list and on disk.
    #[default]
    Pause,
    /// Remove the torrent from the engine and app list, keeping its files.
    Remove,
}

/// A seeding goal for one torrent.
///
/// When both `ratio` and `time_minutes` are set, reaching either one satisfies
/// the goal. With neither set the torrent seeds until the user stops it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct SeedGoal {
    /// Target upload/download ratio; zero is rejected.
    pub ratio: Option<Ratio>,
    /// Target actively-seeded minutes; zero is rejected.
    pub time_minutes: Option<u32>,
    /// Action taken when the goal is reached.
    pub action: SeedGoalAction,
}

impl SeedGoal {
    /// A goal with no limits (seed indefinitely).
    #[must_use]
    pub const fn none() -> Self {
        Self {
            ratio: None,
            time_minutes: None,
            action: SeedGoalAction::Pause,
        }
    }

    /// A ratio goal that pauses the torrent when reached.
    #[must_use]
    pub const fn pause_at_ratio(ratio: Ratio) -> Self {
        Self {
            ratio: Some(ratio),
            time_minutes: None,
            action: SeedGoalAction::Pause,
        }
    }

    /// A time goal that pauses the torrent when reached.
    #[must_use]
    pub const fn pause_after_minutes(time_minutes: u32) -> Self {
        Self {
            ratio: None,
            time_minutes: Some(time_minutes),
            action: SeedGoalAction::Pause,
        }
    }

    /// Returns `true` when at least one limit is configured.
    #[must_use]
    pub const fn is_configured(&self) -> bool {
        self.ratio.is_some() || self.time_minutes.is_some()
    }

    /// Validates configured limits.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.ratio.is_some_and(|ratio| ratio.hundredths() == 0) {
            return Err(CoreError::InvalidInput {
                field: "ratio",
                rule: "zero",
            });
        }
        if let Some(minutes) = self.time_minutes {
            if minutes == 0 {
                return Err(CoreError::InvalidInput {
                    field: "time_minutes",
                    rule: "zero",
                });
            }
            if minutes > MAX_SEED_MINUTES {
                return Err(CoreError::InvalidInput {
                    field: "time_minutes",
                    rule: "too_large",
                });
            }
        }
        Ok(())
    }

    /// Returns `true` when the goal is met by the observed transfer counters
    /// and seeded time.
    ///
    /// `downloaded_bytes` is the cumulative payload downloaded over the
    /// torrent's lifetime (persisted across restarts), matching
    /// `TorrentStats::ratio()`. Ratio goals are never satisfied while nothing
    /// has been downloaded.
    #[must_use]
    pub fn is_reached(&self, uploaded_bytes: u64, downloaded_bytes: u64, seeded_ms: u64) -> bool {
        let ratio_reached = self
            .ratio
            .is_some_and(|goal| goal.is_satisfied_by(uploaded_bytes, downloaded_bytes));
        let time_reached = self
            .time_minutes
            .is_some_and(|minutes| seeded_ms >= u64::from(minutes).saturating_mul(60_000));
        ratio_reached || time_reached
    }
}

/// Accumulates time a torrent spent actively seeding.
///
/// Elapsed time stops while the torrent is queued, paused, or goal-reached,
/// and survives clock rollback by saturating at zero for backward intervals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeedTimer {
    accumulated_ms: u64,
    active_since_ms: Option<u64>,
}

impl SeedTimer {
    /// Creates a stopped timer.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            accumulated_ms: 0,
            active_since_ms: None,
        }
    }

    /// Returns `true` while the timer is running.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.active_since_ms.is_some()
    }

    /// Starts the timer if it is not already running.
    pub fn start(&mut self, now_ms: u64) {
        if self.active_since_ms.is_none() {
            self.active_since_ms = Some(now_ms);
        }
    }

    /// Stops the timer and banks the elapsed interval.
    pub fn stop(&mut self, now_ms: u64) {
        if let Some(started) = self.active_since_ms.take() {
            self.accumulated_ms = self
                .accumulated_ms
                .saturating_add(now_ms.saturating_sub(started));
        }
    }

    /// Returns total seeded milliseconds at `now_ms`.
    #[must_use]
    pub fn elapsed_ms(&self, now_ms: u64) -> u64 {
        let running = self
            .active_since_ms
            .map_or(0, |started| now_ms.saturating_sub(started));
        self.accumulated_ms.saturating_add(running)
    }
}

#[cfg(test)]
mod tests {
    use swarm_domain::Ratio;

    use super::{MAX_SEED_MINUTES, SeedGoal, SeedGoalAction, SeedTimer};
    use crate::error::CoreError;

    #[test]
    fn ratio_and_time_goals_are_evaluated_with_integer_math() {
        let ratio_goal = SeedGoal::pause_at_ratio(Ratio::from_hundredths(150).expect("1.50"));
        assert!(ratio_goal.is_configured());
        assert!(!ratio_goal.is_reached(1_000, 1_000, 0));
        assert!(ratio_goal.is_reached(1_500, 1_000, 0));
        // Nothing downloaded: no ratio goal can be satisfied.
        assert!(!ratio_goal.is_reached(10_000, 0, 0));

        let time_goal = SeedGoal::pause_after_minutes(30);
        assert!(time_goal.is_configured());
        assert!(!time_goal.is_reached(0, 0, 30 * 60_000 - 1));
        assert!(time_goal.is_reached(0, 0, 30 * 60_000));

        let both = SeedGoal {
            ratio: Some(Ratio::from_hundredths(100).expect("1.00")),
            time_minutes: Some(60),
            action: SeedGoalAction::Remove,
        };
        assert!(both.is_reached(1_000, 1_000, 0));
        assert!(both.is_reached(0, 1_000, 60 * 60_000));
        assert!(!both.is_reached(0, 1_000, 0));
        assert!(!SeedGoal::none().is_configured());
        assert!(!SeedGoal::none().is_reached(u64::MAX, 1, u64::MAX));
    }

    #[test]
    fn validation_rejects_zero_and_oversized_goals() {
        assert_eq!(SeedGoal::none().validate(), Ok(()));
        let zero_ratio = SeedGoal {
            ratio: Some(Ratio::from_hundredths(0).expect("zero ratio")),
            ..SeedGoal::none()
        };
        assert_eq!(
            zero_ratio.validate(),
            Err(CoreError::InvalidInput {
                field: "ratio",
                rule: "zero"
            })
        );
        let zero_time = SeedGoal {
            time_minutes: Some(0),
            ..SeedGoal::none()
        };
        assert_eq!(
            zero_time.validate(),
            Err(CoreError::InvalidInput {
                field: "time_minutes",
                rule: "zero"
            })
        );
        let too_long = SeedGoal {
            time_minutes: Some(MAX_SEED_MINUTES.saturating_add(1)),
            ..SeedGoal::none()
        };
        assert_eq!(
            too_long.validate(),
            Err(CoreError::InvalidInput {
                field: "time_minutes",
                rule: "too_large"
            })
        );
        let max = SeedGoal {
            time_minutes: Some(MAX_SEED_MINUTES),
            ..SeedGoal::none()
        };
        assert_eq!(max.validate(), Ok(()));
    }

    #[test]
    fn seed_timer_accumulates_only_while_running() {
        let mut timer = SeedTimer::new();
        assert!(!timer.is_running());
        assert_eq!(timer.elapsed_ms(5_000), 0);
        timer.start(1_000);
        timer.start(2_000);
        assert!(timer.is_running());
        assert_eq!(timer.elapsed_ms(4_000), 3_000);
        timer.stop(4_500);
        assert!(!timer.is_running());
        assert_eq!(timer.elapsed_ms(10_000), 3_500);
        timer.stop(20_000);
        assert_eq!(timer.elapsed_ms(20_000), 3_500);
        timer.start(21_000);
        assert_eq!(timer.elapsed_ms(22_000), 4_500);
        // Clock moving backwards saturates instead of underflowing.
        assert_eq!(timer.elapsed_ms(20_000), 3_500);
        assert_eq!(timer.elapsed_ms(u64::MAX), u64::MAX - 17_500);
        let mut saturating = SeedTimer::new();
        saturating.start(0);
        saturating.stop(1_000);
        saturating.start(0);
        assert_eq!(saturating.elapsed_ms(u64::MAX), u64::MAX);
    }

    #[test]
    fn seed_goal_serde_round_trips_and_rejects_unknown_fields() {
        let goal = SeedGoal {
            ratio: Some(Ratio::from_hundredths(225).expect("2.25")),
            time_minutes: Some(90),
            action: SeedGoalAction::Remove,
        };
        let json = serde_json::to_string(&goal).expect("serialize goal");
        assert_eq!(json, r#"{"ratio":225,"timeMinutes":90,"action":"remove"}"#);
        let parsed: SeedGoal = serde_json::from_str(&json).expect("deserialize goal");
        assert_eq!(parsed, goal);
        assert!(serde_json::from_str::<SeedGoal>(r#"{"unknown":true}"#).is_err());
        assert!(
            serde_json::from_str::<SeedGoal>(r#"{"ratio":1000001}"#).is_err(),
            "ratio above the domain maximum is rejected during deserialization"
        );
        let empty: SeedGoal = serde_json::from_str("{}").expect("defaults fill missing fields");
        assert_eq!(empty, SeedGoal::none());
    }
}
