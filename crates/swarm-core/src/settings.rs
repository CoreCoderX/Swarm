//! Typed application settings and their persistence over the `Store` seam.
//!
//! Settings are persisted as four versioned JSON sections in the settings
//! table. Each section is validated after loading; a missing, malformed, or
//! out-of-range section falls back to its default with a warning that carries
//! only the section token (never stored values). Secrets never belong here:
//! `swarm-store` rejects keys that name secret material, and API keys live in
//! the OS keychain behind `SecretStore`.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use swarm_domain::Rate;
use swarm_engine::{MAX_RATE_BPS, RateLimits as EngineRateLimits};
use swarm_store::Store;

use crate::actions::CompletionActions;
use crate::clock::LocalTime;
use crate::error::CoreError;
use crate::goals::SeedGoal;
use crate::queue::QueueLimits;
use crate::scheduler::SpeedSchedule;

/// Persisted settings key for queue limits (format version 1).
pub const SETTING_QUEUE_KEY: &str = "settings.queue.v1";
/// Persisted settings key for speed limits and schedule (format version 1).
pub const SETTING_SPEED_KEY: &str = "settings.speed.v1";
/// Persisted settings key for default seeding goal (format version 1).
pub const SETTING_SEEDING_KEY: &str = "settings.seeding.v1";
/// Persisted settings key for completion actions (format version 1).
pub const SETTING_COMPLETION_KEY: &str = "settings.completion.v1";

/// Default alternate download limit (512 KiB/s).
pub const DEFAULT_ALT_DOWNLOAD_BPS: u64 = 512 * 1_024;
/// Default alternate upload limit (128 KiB/s).
pub const DEFAULT_ALT_UPLOAD_BPS: u64 = 128 * 1_024;

/// Session-wide upload and download limits.
///
/// A zero rate means unlimited; non-zero rates are capped at the engine's
/// [`MAX_RATE_BPS`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeedLimits {
    /// Download limit in bytes per second; zero is unlimited.
    pub download_bps: Rate,
    /// Upload limit in bytes per second; zero is unlimited.
    pub upload_bps: Rate,
}

impl SpeedLimits {
    /// Unlimited transfer rates.
    pub const UNLIMITED: Self = Self {
        download_bps: Rate::ZERO,
        upload_bps: Rate::ZERO,
    };

    /// Creates limits from download and upload rates.
    #[must_use]
    pub const fn new(download_bps: Rate, upload_bps: Rate) -> Self {
        Self {
            download_bps,
            upload_bps,
        }
    }

    /// Validates that both limits fit the engine's accepted range.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.download_bps.get() > MAX_RATE_BPS {
            return Err(CoreError::InvalidInput {
                field: "download_bps",
                rule: "out_of_range",
            });
        }
        if self.upload_bps.get() > MAX_RATE_BPS {
            return Err(CoreError::InvalidInput {
                field: "upload_bps",
                rule: "out_of_range",
            });
        }
        Ok(())
    }

    /// Converts these validated limits into the engine's rate-limit type.
    #[must_use]
    pub const fn to_engine(self) -> EngineRateLimits {
        EngineRateLimits::new(self.download_bps, self.upload_bps)
    }
}

/// Normal limits, alternate limits, and the weekly alternate-speed schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeedSettings {
    /// Limits used outside alternate-speed windows.
    pub normal: SpeedLimits,
    /// Limits used while an alternate-speed window is active.
    pub alternate: SpeedLimits,
    /// Weekly local-time schedule selecting the alternate limits.
    pub schedule: SpeedSchedule,
}

impl Default for SpeedSettings {
    fn default() -> Self {
        Self {
            normal: SpeedLimits::UNLIMITED,
            alternate: SpeedLimits::new(
                Rate::new(DEFAULT_ALT_DOWNLOAD_BPS),
                Rate::new(DEFAULT_ALT_UPLOAD_BPS),
            ),
            schedule: SpeedSchedule::default(),
        }
    }
}

impl SpeedSettings {
    /// Validates both limit sets and the schedule.
    pub fn validate(&self) -> Result<(), CoreError> {
        self.normal.validate()?;
        self.alternate.validate()?;
        self.schedule.validate()?;
        Ok(())
    }

    /// Returns the effective limits at `local` and whether they are the
    /// alternate limits.
    #[must_use]
    pub fn effective_at(&self, local: LocalTime) -> (SpeedLimits, bool) {
        if self.schedule.is_alt_active(local) {
            (self.alternate, true)
        } else {
            (self.normal, false)
        }
    }
}

/// Complete typed application settings owned by the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    /// Active-slot queue limits.
    pub queue: QueueLimits,
    /// Transfer limits and alternate-speed schedule.
    pub speed: SpeedSettings,
    /// Default seeding goal applied to torrents without an override.
    pub seeding: SeedGoal,
    /// Actions requested when a torrent completes.
    pub completion: CompletionActions,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            queue: QueueLimits::default(),
            speed: SpeedSettings::default(),
            seeding: SeedGoal::none(),
            completion: CompletionActions::default(),
        }
    }
}

impl AppSettings {
    /// Validates every setting before it is applied or persisted.
    pub fn validate(&self) -> Result<(), CoreError> {
        self.queue.validate()?;
        self.speed.validate()?;
        self.seeding.validate()?;
        self.completion.validate()?;
        Ok(())
    }
}

/// Loads and persists typed settings over the `Store` seam.
#[derive(Debug, Clone, Copy, Default)]
pub struct SettingsService;

impl SettingsService {
    /// Creates a settings service.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Loads every settings section, falling back to defaults for missing or
    /// invalid sections.
    ///
    /// Storage failures are returned; malformed stored values are replaced by
    /// defaults and logged with only the section token.
    pub async fn load(&self, store: &dyn Store) -> Result<AppSettings, CoreError> {
        let queue_section = load_section::<QueueLimits>(store, SETTING_QUEUE_KEY, "queue").await?;
        let queue = match queue_section {
            Some(limits) if limits.validate().is_ok() => limits,
            Some(_) => invalid_section("queue", QueueLimits::default()),
            None => QueueLimits::default(),
        };
        let speed_section =
            load_section::<SpeedSettings>(store, SETTING_SPEED_KEY, "speed").await?;
        let speed = match speed_section {
            Some(speed) if speed.validate().is_ok() => speed,
            Some(_) => invalid_section("speed", SpeedSettings::default()),
            None => SpeedSettings::default(),
        };
        let seeding_section =
            load_section::<SeedGoal>(store, SETTING_SEEDING_KEY, "seeding").await?;
        let seeding = match seeding_section {
            Some(goal) if goal.validate().is_ok() => goal,
            Some(_) => invalid_section("seeding", SeedGoal::none()),
            None => SeedGoal::none(),
        };
        let completion_section =
            load_section::<CompletionActions>(store, SETTING_COMPLETION_KEY, "completion").await?;
        let completion = match completion_section {
            Some(actions) if actions.validate().is_ok() => actions,
            Some(_) => invalid_section("completion", CompletionActions::default()),
            None => CompletionActions::default(),
        };
        Ok(AppSettings {
            queue,
            speed,
            seeding,
            completion,
        })
    }

    /// Validates and persists the queue limits.
    pub async fn save_queue(
        &self,
        store: &dyn Store,
        limits: &QueueLimits,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        limits.validate()?;
        write_section(store, SETTING_QUEUE_KEY, "queue", limits, updated_at_ms).await
    }

    /// Validates and persists the speed settings.
    pub async fn save_speed(
        &self,
        store: &dyn Store,
        speed: &SpeedSettings,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        speed.validate()?;
        write_section(store, SETTING_SPEED_KEY, "speed", speed, updated_at_ms).await
    }

    /// Validates and persists the default seeding goal.
    pub async fn save_seeding(
        &self,
        store: &dyn Store,
        goal: &SeedGoal,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        goal.validate()?;
        write_section(store, SETTING_SEEDING_KEY, "seeding", goal, updated_at_ms).await
    }

    /// Validates and persists the completion actions.
    pub async fn save_completion(
        &self,
        store: &dyn Store,
        actions: &CompletionActions,
        updated_at_ms: u64,
    ) -> Result<(), CoreError> {
        actions.validate()?;
        write_section(
            store,
            SETTING_COMPLETION_KEY,
            "completion",
            actions,
            updated_at_ms,
        )
        .await
    }
}

async fn load_section<T: DeserializeOwned>(
    store: &dyn Store,
    key: &'static str,
    section: &'static str,
) -> Result<Option<T>, CoreError> {
    let raw = store.get_setting(key).await?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    if let Ok(value) = serde_json::from_str::<T>(&raw) {
        Ok(Some(value))
    } else {
        tracing::warn!(
            section,
            rule = "invalid_value",
            "ignoring invalid stored settings section"
        );
        Ok(None)
    }
}

async fn write_section<T: Serialize + ?Sized>(
    store: &dyn Store,
    key: &'static str,
    section: &'static str,
    value: &T,
    updated_at_ms: u64,
) -> Result<(), CoreError> {
    let json = serde_json::to_string(value).map_err(|_| CoreError::Encode { section })?;
    store
        .set_setting(key, &json, updated_at_ms)
        .await
        .map_err(CoreError::Store)
}

fn invalid_section<T>(section: &'static str, fallback: T) -> T {
    tracing::warn!(
        section,
        rule = "invalid_value",
        "ignoring invalid stored settings section"
    );
    fallback
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use swarm_domain::Rate;
    use swarm_store::{SqliteStore, Store};

    use super::{
        AppSettings, CompletionActions, CoreError, QueueLimits, SETTING_COMPLETION_KEY,
        SETTING_QUEUE_KEY, SETTING_SEEDING_KEY, SETTING_SPEED_KEY, SeedGoal, SettingsService,
        SpeedLimits, SpeedSettings,
    };
    use crate::clock::{LocalTime, Weekday};
    use crate::goals::SeedGoalAction;
    use crate::scheduler::{DaySet, SpeedSchedule};

    #[test]
    fn defaults_are_valid_and_alternate_schedule_is_off() {
        let settings = AppSettings::default();
        assert_eq!(settings.validate(), Ok(()));
        assert_eq!(settings.queue, QueueLimits::new(3, 3));
        assert_eq!(settings.speed.normal, SpeedLimits::UNLIMITED);
        assert_eq!(
            settings.speed.alternate,
            SpeedLimits::new(Rate::new(512 * 1_024), Rate::new(128 * 1_024))
        );
        assert!(!settings.speed.schedule.enabled);
        assert_eq!(settings.seeding, SeedGoal::none());
        assert!(settings.completion.notify);
        assert!(settings.completion.run_program.is_none());
    }

    #[test]
    fn speed_settings_select_alternate_limits_within_the_window() {
        let speed = SpeedSettings {
            normal: SpeedLimits::new(Rate::new(9_000), Rate::new(8_000)),
            alternate: SpeedLimits::new(Rate::new(1_000), Rate::new(500)),
            schedule: SpeedSchedule {
                enabled: true,
                days: DaySet::WEEKDAYS,
                start_minute: 9 * 60,
                end_minute: 17 * 60,
            },
        };
        assert_eq!(speed.validate(), Ok(()));
        let inside = LocalTime::new(Weekday::Monday, 12, 0).expect("local");
        let (limits, alternate) = speed.effective_at(inside);
        assert!(alternate);
        assert_eq!(limits, speed.alternate);
        let outside = LocalTime::new(Weekday::Monday, 8, 59).expect("local");
        let (limits, alternate) = speed.effective_at(outside);
        assert!(!alternate);
        assert_eq!(limits, speed.normal);
    }

    #[test]
    fn validation_rejects_out_of_range_rates_and_empty_schedule_days() {
        let bad_rate = SpeedLimits::new(Rate::new(swarm_engine::MAX_RATE_BPS + 1), Rate::ZERO);
        assert_eq!(
            bad_rate.validate(),
            Err(CoreError::InvalidInput {
                field: "download_bps",
                rule: "out_of_range"
            })
        );
        let bad_upload = SpeedLimits::new(Rate::ZERO, Rate::new(swarm_engine::MAX_RATE_BPS + 1));
        assert_eq!(
            bad_upload.validate(),
            Err(CoreError::InvalidInput {
                field: "upload_bps",
                rule: "out_of_range"
            })
        );
        let bad_schedule = SpeedSettings {
            schedule: SpeedSchedule {
                enabled: true,
                days: DaySet::NONE,
                start_minute: 0,
                end_minute: 60,
            },
            ..SpeedSettings::default()
        };
        assert_eq!(
            bad_schedule.validate(),
            Err(CoreError::InvalidInput {
                field: "days",
                rule: "empty"
            })
        );
    }

    #[tokio::test]
    async fn settings_round_trip_through_the_store() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        let empty = service.load(&store).await.expect("empty load");
        assert_eq!(empty, AppSettings::default());

        let queue = QueueLimits::new(7, 2);
        let speed = SpeedSettings {
            normal: SpeedLimits::new(Rate::new(800_000), Rate::new(200_000)),
            alternate: SpeedLimits::new(Rate::new(100_000), Rate::new(20_000)),
            schedule: SpeedSchedule {
                enabled: true,
                days: DaySet::WEEKEND,
                start_minute: 1_320,
                end_minute: 360,
            },
        };
        let seeding = SeedGoal {
            ratio: Some(swarm_domain::Ratio::from_hundredths(250).expect("2.50")),
            time_minutes: Some(120),
            action: SeedGoalAction::Remove,
        };
        let completion = CompletionActions {
            notify: false,
            open_folder: true,
            run_program: Some(crate::actions::ProgramAction {
                program: "notify-send".to_owned(),
                args: vec!["Swarm".to_owned(), "done".to_owned()],
            }),
        };
        service
            .save_queue(&store, &queue, 10)
            .await
            .expect("save queue");
        service
            .save_speed(&store, &speed, 20)
            .await
            .expect("save speed");
        service
            .save_seeding(&store, &seeding, 30)
            .await
            .expect("save seeding");
        service
            .save_completion(&store, &completion, 40)
            .await
            .expect("save completion");

        let loaded = service.load(&store).await.expect("load");
        assert_eq!(
            loaded,
            AppSettings {
                queue,
                speed,
                seeding,
                completion,
            }
        );
        for key in [
            SETTING_QUEUE_KEY,
            SETTING_SPEED_KEY,
            SETTING_SEEDING_KEY,
            SETTING_COMPLETION_KEY,
        ] {
            assert!(store.get_setting(key).await.expect("read").is_some());
        }
    }

    #[tokio::test]
    async fn invalid_stored_sections_fall_back_to_defaults_without_logging_values() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        store
            .set_setting(
                SETTING_QUEUE_KEY,
                r#"{"maxActiveDownloads":0,"maxActiveSeeds":2}"#,
                1,
            )
            .await
            .expect("write invalid limits");
        store
            .set_setting(SETTING_SPEED_KEY, r#"{"normal":{"downloadBps":9000000000,"uploadBps":0},"alternate":{"downloadBps":0,"uploadBps":0},"schedule":{"enabled":false,"days":127,"startMinute":0,"endMinute":0}}"#, 2)
            .await
            .expect("write invalid speed");
        store
            .set_setting(SETTING_SEEDING_KEY, "null", 3)
            .await
            .expect("write malformed seeding");
        store
            .set_setting(
                SETTING_COMPLETION_KEY,
                r#"{"notify":true,"openFolder":false,"runProgram":{"program":"","args":[]}}"#,
                4,
            )
            .await
            .expect("write invalid completion");
        let loaded = service.load(&store).await.expect("load");
        assert_eq!(loaded, AppSettings::default());
    }

    #[tokio::test]
    async fn invalid_settings_are_rejected_before_reaching_the_store() {
        let store = SqliteStore::open_in_memory().await.expect("store");
        let service = SettingsService::new();
        let bad_limits = QueueLimits::new(0, 1);
        assert!(matches!(
            service.save_queue(&store, &bad_limits, 1).await,
            Err(CoreError::InvalidInput {
                field: "max_active_downloads",
                rule: "zero"
            })
        ));
        assert_eq!(
            store.list_settings().await.expect("list"),
            BTreeMap::default()
        );

        let bad_goal = SeedGoal {
            time_minutes: Some(0),
            ..SeedGoal::none()
        };
        assert!(matches!(
            service.save_seeding(&store, &bad_goal, 1).await,
            Err(CoreError::InvalidInput {
                field: "time_minutes",
                rule: "zero"
            })
        ));
        let bad_completion = CompletionActions {
            run_program: Some(crate::actions::ProgramAction {
                program: String::new(),
                args: Vec::new(),
            }),
            ..CompletionActions::default()
        };
        assert!(matches!(
            service.save_completion(&store, &bad_completion, 1).await,
            Err(CoreError::InvalidInput {
                field: "program",
                rule: "empty"
            })
        ));
    }
}
