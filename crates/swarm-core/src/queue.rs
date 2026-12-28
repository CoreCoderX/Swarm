//! Active-slot queue rules for downloads and seeds.
//!
//! [`QueueManager`] is a pure state machine: it knows the stable queue order,
//! each torrent's desired state and force-start flag, and which active slots
//! are currently granted. [`QueueManager::reconcile`] compares that state with
//! the latest torrent facts and returns the exact engine transitions needed to
//! obey the configured limits. Callers persist queue order and call the engine;
//! no IO happens here, so the rules are deterministic and property-tested.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use swarm_domain::InfoHash;

use crate::error::CoreError;

/// Default maximum number of non-forced active downloads.
pub const DEFAULT_MAX_ACTIVE_DOWNLOADS: usize = 3;

/// Default maximum number of non-forced active seeds.
pub const DEFAULT_MAX_ACTIVE_SEEDS: usize = 3;

/// Active-slot limits for the queue.
///
/// A value of zero is invalid: at least one download and one seed slot must be
/// allowed. Force-started torrents bypass these limits by design.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueueLimits {
    /// Maximum number of non-forced torrents actively downloading.
    pub max_active_downloads: usize,
    /// Maximum number of non-forced torrents actively seeding.
    pub max_active_seeds: usize,
}

impl QueueLimits {
    /// Creates limits from download and seed slot counts.
    #[must_use]
    pub const fn new(max_active_downloads: usize, max_active_seeds: usize) -> Self {
        Self {
            max_active_downloads,
            max_active_seeds,
        }
    }

    /// Validates that both limits are at least one.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.max_active_downloads == 0 {
            return Err(CoreError::InvalidInput {
                field: "max_active_downloads",
                rule: "zero",
            });
        }
        if self.max_active_seeds == 0 {
            return Err(CoreError::InvalidInput {
                field: "max_active_seeds",
                rule: "zero",
            });
        }
        Ok(())
    }
}

impl Default for QueueLimits {
    fn default() -> Self {
        Self {
            max_active_downloads: DEFAULT_MAX_ACTIVE_DOWNLOADS,
            max_active_seeds: DEFAULT_MAX_ACTIVE_SEEDS,
        }
    }
}

/// Whether the user wants a torrent to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueIntent {
    /// The user wants the torrent active; it runs when a slot is available or
    /// when it is force-started.
    Active,
    /// The user paused the torrent.
    Paused,
}

/// Active-slot pool a torrent counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotClass {
    /// Incomplete torrent occupying a download slot.
    Download,
    /// Complete torrent occupying a seed slot.
    Seed,
}

/// Observed facts about one torrent that affect queue eligibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueueFacts {
    /// The torrent's selected data is fully verified on disk.
    pub complete: bool,
    /// The engine reported a failure or a core engine operation failed.
    pub failed: bool,
    /// A configured seeding goal has been reached and stops the torrent.
    pub goal_reached: bool,
}

/// One torrent's queue state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntry {
    info_hash: InfoHash,
    intent: QueueIntent,
    force_start: bool,
    active: Option<SlotClass>,
}

impl QueueEntry {
    /// Canonical torrent info hash.
    #[must_use]
    pub const fn info_hash(&self) -> InfoHash {
        self.info_hash
    }

    /// User-requested run state.
    #[must_use]
    pub const fn intent(&self) -> QueueIntent {
        self.intent
    }

    /// Whether the torrent bypasses queue limits.
    #[must_use]
    pub const fn force_start(&self) -> bool {
        self.force_start
    }

    /// Slot currently granted by the queue, if any.
    #[must_use]
    pub const fn active(&self) -> Option<SlotClass> {
        self.active
    }
}

/// A torrent that gained an active slot during [`QueueManager::reconcile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueStart {
    /// Torrent that should be resumed.
    pub info_hash: InfoHash,
    /// Slot class granted to the torrent.
    pub class: SlotClass,
}

/// Engine transitions produced by [`QueueManager::reconcile`].
///
/// A torrent that moved from an active download slot to an active seed slot
/// (because its download completed) appears in neither list: the engine keeps
/// seeding it and only its accounting class changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QueuePlan {
    /// Torrents that just gained an active slot and should be resumed.
    pub starts: Vec<QueueStart>,
    /// Torrents that lost their active slot and should be paused.
    pub pauses: Vec<InfoHash>,
}

impl QueuePlan {
    /// Returns `true` when no engine transition is required.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.starts.is_empty() && self.pauses.is_empty()
    }
}

/// Pure active-slot queue manager.
///
/// Entries are kept in activation order. `reconcile` never changes that order;
/// order changes only through [`QueueManager::insert`],
/// [`QueueManager::remove`], and [`QueueManager::reorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueManager {
    limits: QueueLimits,
    entries: Vec<QueueEntry>,
}

impl QueueManager {
    /// Creates an empty queue with validated limits.
    pub fn new(limits: QueueLimits) -> Result<Self, CoreError> {
        limits.validate()?;
        Ok(Self {
            limits,
            entries: Vec::new(),
        })
    }

    /// Returns the configured limits.
    #[must_use]
    pub const fn limits(&self) -> QueueLimits {
        self.limits
    }

    /// Returns the number of queued torrents.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no torrents are queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the queue order as info hashes.
    #[must_use]
    pub fn order(&self) -> Vec<InfoHash> {
        self.entries.iter().map(|entry| entry.info_hash).collect()
    }

    /// Iterates entries in queue order.
    pub fn iter(&self) -> impl Iterator<Item = &QueueEntry> {
        self.entries.iter()
    }

    /// Returns one entry by info hash.
    #[must_use]
    pub fn get(&self, info_hash: InfoHash) -> Option<&QueueEntry> {
        self.entries
            .iter()
            .find(|entry| entry.info_hash == info_hash)
    }

    /// Returns `true` when the info hash is queued.
    #[must_use]
    pub fn contains(&self, info_hash: InfoHash) -> bool {
        self.get(info_hash).is_some()
    }

    /// Returns the active slot granted to a torrent, if any.
    #[must_use]
    pub fn active_class(&self, info_hash: InfoHash) -> Option<SlotClass> {
        self.get(info_hash).and_then(|entry| entry.active)
    }

    fn entry_mut(&mut self, info_hash: InfoHash) -> Result<&mut QueueEntry, CoreError> {
        self.entries
            .iter_mut()
            .find(|entry| entry.info_hash == info_hash)
            .ok_or(CoreError::TorrentNotFound { info_hash })
    }

    /// Appends a torrent to the back of the queue with an inactive slot.
    pub fn insert(&mut self, info_hash: InfoHash, intent: QueueIntent) -> Result<(), CoreError> {
        if self.contains(info_hash) {
            return Err(CoreError::TorrentExists { info_hash });
        }
        self.entries.push(QueueEntry {
            info_hash,
            intent,
            force_start: false,
            active: None,
        });
        Ok(())
    }

    /// Removes a torrent from the queue, freeing any active slot.
    ///
    /// Callers reconcile afterwards to grant the freed slot to the next
    /// eligible torrent.
    pub fn remove(&mut self, info_hash: InfoHash) -> Option<QueueEntry> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.info_hash == info_hash)?;
        Some(self.entries.remove(index))
    }

    /// Marks a torrent as paused by the user and clears force-start.
    pub fn pause(&mut self, info_hash: InfoHash) -> Result<(), CoreError> {
        let entry = self.entry_mut(info_hash)?;
        entry.intent = QueueIntent::Paused;
        entry.force_start = false;
        Ok(())
    }

    /// Marks a torrent as desired-active without force-start.
    pub fn resume(&mut self, info_hash: InfoHash) -> Result<(), CoreError> {
        let entry = self.entry_mut(info_hash)?;
        entry.intent = QueueIntent::Active;
        entry.force_start = false;
        Ok(())
    }

    /// Marks a torrent as desired-active and force-started.
    ///
    /// Force-started torrents bypass the active-slot limits until paused,
    /// resumed normally, or explicitly cleared.
    pub fn force_start(&mut self, info_hash: InfoHash) -> Result<(), CoreError> {
        let entry = self.entry_mut(info_hash)?;
        entry.intent = QueueIntent::Active;
        entry.force_start = true;
        Ok(())
    }

    /// Clears the force-start flag while keeping the torrent desired-active.
    pub fn clear_force_start(&mut self, info_hash: InfoHash) -> Result<(), CoreError> {
        let entry = self.entry_mut(info_hash)?;
        entry.force_start = false;
        Ok(())
    }

    /// Replaces the queue limits after validation.
    pub fn set_limits(&mut self, limits: QueueLimits) -> Result<(), CoreError> {
        limits.validate()?;
        self.limits = limits;
        Ok(())
    }

    /// Checks that `order` is a permutation of the queued info hashes.
    ///
    /// Returns `InvalidInput { field: "queue_order", rule: "mismatch" }`
    /// otherwise.
    pub fn validate_order(&self, order: &[InfoHash]) -> Result<(), CoreError> {
        let mismatch = || CoreError::InvalidInput {
            field: "queue_order",
            rule: "mismatch",
        };
        if order.len() != self.entries.len() {
            return Err(mismatch());
        }
        let mut seen = std::collections::BTreeSet::new();
        for info_hash in order {
            if !seen.insert(*info_hash) || !self.contains(*info_hash) {
                return Err(mismatch());
            }
        }
        Ok(())
    }

    /// Rewrites the queue order atomically.
    ///
    /// `order` must contain every queued info hash exactly once; otherwise the
    /// order is unchanged and `InvalidInput` is returned.
    pub fn reorder(&mut self, order: &[InfoHash]) -> Result<(), CoreError> {
        self.validate_order(order)?;
        let mut by_hash: BTreeMap<InfoHash, QueueEntry> = self
            .entries
            .drain(..)
            .map(|entry| (entry.info_hash, entry))
            .collect();
        let mut reordered = Vec::with_capacity(order.len());
        for info_hash in order {
            if let Some(entry) = by_hash.remove(info_hash) {
                reordered.push(entry);
            }
        }
        self.entries = reordered;
        Ok(())
    }

    /// Recomputes active slots from facts and returns the required engine
    /// transitions.
    ///
    /// Rules:
    /// - Paused, failed, and goal-reached torrents never hold a slot.
    /// - Eligible force-started torrents always hold a slot and do not count
    ///   against the limits.
    /// - A non-forced torrent keeps its slot while it stays eligible in the
    ///   same class (download versus seed).
    /// - Excess non-forced slots are released from the highest queue position
    ///   first, so earlier torrents keep running.
    /// - Free slots are granted to waiting eligible torrents in queue order.
    pub fn reconcile(&mut self, facts: &BTreeMap<InfoHash, QueueFacts>) -> QueuePlan {
        struct Desired {
            class: SlotClass,
            forced: bool,
            eligible: bool,
            previous: Option<SlotClass>,
            next: Option<SlotClass>,
        }

        let mut desired: Vec<Desired> = self
            .entries
            .iter()
            .map(|entry| {
                let fact = facts.get(&entry.info_hash).copied().unwrap_or_default();
                let eligible =
                    entry.intent == QueueIntent::Active && !fact.failed && !fact.goal_reached;
                let class = if fact.complete {
                    SlotClass::Seed
                } else {
                    SlotClass::Download
                };
                let next = if eligible && entry.force_start {
                    Some(class)
                } else {
                    None
                };
                Desired {
                    class,
                    forced: entry.force_start,
                    eligible,
                    previous: entry.active,
                    next,
                }
            })
            .collect();

        for item in &mut desired {
            if item.next.is_none()
                && item.eligible
                && !item.forced
                && item.previous == Some(item.class)
            {
                item.next = Some(item.class);
            }
        }

        let classes = [
            (SlotClass::Download, self.limits.max_active_downloads),
            (SlotClass::Seed, self.limits.max_active_seeds),
        ];

        for (class, limit) in classes {
            let mut count = desired
                .iter()
                .filter(|item| item.next == Some(class) && !item.forced)
                .count();
            for item in desired.iter_mut().rev() {
                if count <= limit {
                    break;
                }
                if item.next == Some(class) && !item.forced {
                    item.next = None;
                    count = count.saturating_sub(1);
                }
            }
        }

        for (class, limit) in classes {
            let mut count = desired
                .iter()
                .filter(|item| item.next == Some(class) && !item.forced)
                .count();
            if count >= limit {
                continue;
            }
            for item in &mut desired {
                if count >= limit {
                    break;
                }
                if item.next.is_none() && item.eligible && !item.forced && item.class == class {
                    item.next = Some(class);
                    count = count.saturating_add(1);
                }
            }
        }

        let mut plan = QueuePlan::default();
        for (entry, item) in self.entries.iter_mut().zip(desired.iter()) {
            let previous = entry.active;
            entry.active = item.next;
            match (previous, item.next) {
                (None, Some(class)) => plan.starts.push(QueueStart {
                    info_hash: entry.info_hash,
                    class,
                }),
                (Some(_), None) => plan.pauses.push(entry.info_hash),
                (Some(_), Some(_)) | (None, None) => {}
            }
        }
        plan
    }

    /// Counts active non-forced download and seed slots.
    #[must_use]
    pub fn active_counts(&self) -> (usize, usize) {
        let mut downloads = 0usize;
        let mut seeds = 0usize;
        for entry in &self.entries {
            if entry.force_start {
                continue;
            }
            match entry.active {
                Some(SlotClass::Download) => downloads = downloads.saturating_add(1),
                Some(SlotClass::Seed) => seeds = seeds.saturating_add(1),
                None => {}
            }
        }
        (downloads, seeds)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;
    use swarm_domain::InfoHash;

    use super::{
        QueueFacts, QueueIntent, QueueLimits, QueueManager, QueuePlan, QueueStart, SlotClass,
    };
    use crate::error::CoreError;

    fn hash(index: u8) -> InfoHash {
        InfoHash::from_bytes([index.wrapping_add(1); 20])
    }

    fn facts(entries: &[(u8, QueueFacts)]) -> BTreeMap<InfoHash, QueueFacts> {
        entries
            .iter()
            .map(|(index, fact)| (hash(*index), *fact))
            .collect()
    }

    fn complete() -> QueueFacts {
        QueueFacts {
            complete: true,
            ..QueueFacts::default()
        }
    }

    #[test]
    fn limits_reject_zero_and_serde_round_trips() {
        assert!(QueueLimits::new(0, 1).validate().is_err());
        assert!(QueueLimits::new(1, 0).validate().is_err());
        let limits = QueueLimits::new(2, 4);
        assert_eq!(limits.validate(), Ok(()));
        let json = serde_json::to_string(&limits).expect("serialize limits");
        assert_eq!(json, r#"{"maxActiveDownloads":2,"maxActiveSeeds":4}"#);
        let parsed: QueueLimits = serde_json::from_str(&json).expect("deserialize limits");
        assert_eq!(parsed, limits);
        assert!(serde_json::from_str::<QueueLimits>(r#"{"maxActiveDownloads":2}"#).is_err());
    }

    #[test]
    fn starts_waiting_torrents_in_queue_order_up_to_the_limit() {
        let mut queue = QueueManager::new(QueueLimits::new(2, 1)).expect("queue");
        for index in 0..4 {
            queue
                .insert(hash(index), QueueIntent::Active)
                .expect("insert");
        }
        let plan = queue.reconcile(&BTreeMap::new());
        assert_eq!(
            plan,
            QueuePlan {
                starts: vec![
                    QueueStart {
                        info_hash: hash(0),
                        class: SlotClass::Download,
                    },
                    QueueStart {
                        info_hash: hash(1),
                        class: SlotClass::Download,
                    },
                ],
                pauses: Vec::new(),
            }
        );
        assert_eq!(queue.active_counts(), (2, 0));
        assert_eq!(queue.order(), vec![hash(0), hash(1), hash(2), hash(3)]);
        // A second reconcile without changes is a no-op.
        assert!(queue.reconcile(&BTreeMap::new()).is_empty());

        // Pausing an active torrent frees its slot; the next queued torrent starts.
        queue.pause(hash(0)).expect("pause");
        let plan = queue.reconcile(&BTreeMap::new());
        assert_eq!(plan.pauses, vec![hash(0)]);
        assert_eq!(
            plan.starts,
            vec![QueueStart {
                info_hash: hash(2),
                class: SlotClass::Download,
            }]
        );
        assert_eq!(queue.active_class(hash(0)), None);
        assert_eq!(queue.active_class(hash(1)), Some(SlotClass::Download));
        assert_eq!(queue.active_class(hash(2)), Some(SlotClass::Download));
        assert_eq!(queue.active_class(hash(3)), None);
    }

    #[test]
    fn force_start_bypasses_limits_and_is_cleared_by_pause_or_resume() {
        let mut queue = QueueManager::new(QueueLimits::new(1, 1)).expect("queue");
        for index in 0..3 {
            queue
                .insert(hash(index), QueueIntent::Active)
                .expect("insert");
        }
        queue.force_start(hash(2)).expect("force start");
        let plan = queue.reconcile(&BTreeMap::new());
        assert_eq!(
            plan.starts,
            vec![
                QueueStart {
                    info_hash: hash(0),
                    class: SlotClass::Download,
                },
                QueueStart {
                    info_hash: hash(2),
                    class: SlotClass::Download,
                },
            ]
        );
        assert_eq!(queue.active_counts(), (1, 0));
        assert_eq!(queue.active_class(hash(2)), Some(SlotClass::Download));
        assert!(
            queue
                .get(hash(2))
                .is_some_and(super::QueueEntry::force_start)
        );

        // Clearing force-start releases the extra slot from the highest position.
        queue.clear_force_start(hash(2)).expect("clear force");
        let plan = queue.reconcile(&BTreeMap::new());
        assert_eq!(plan.pauses, vec![hash(2)]);
        assert_eq!(queue.active_class(hash(0)), Some(SlotClass::Download));
        assert_eq!(queue.active_class(hash(2)), None);

        // Pausing clears force-start; resuming does not restore it.
        queue.force_start(hash(2)).expect("force start again");
        queue.reconcile(&BTreeMap::new());
        queue.pause(hash(2)).expect("pause");
        assert!(queue.get(hash(2)).is_some_and(|entry| !entry.force_start()));
        queue.reconcile(&BTreeMap::new());
        queue.resume(hash(2)).expect("resume");
        assert_eq!(queue.active_class(hash(2)), None);
    }

    #[test]
    fn completing_a_torrent_moves_it_from_download_to_seed_accounting() {
        let mut queue = QueueManager::new(QueueLimits::new(2, 1)).expect("queue");
        for index in 0..3 {
            queue
                .insert(hash(index), QueueIntent::Active)
                .expect("insert");
        }
        queue.reconcile(&BTreeMap::new());
        assert_eq!(queue.active_counts(), (2, 0));
        // Torrent 0 completes while active and takes the free seed slot; its
        // freed download slot immediately goes to the waiting third torrent.
        let plan = queue.reconcile(&facts(&[(0, complete())]));
        assert_eq!(
            plan,
            QueuePlan {
                starts: vec![QueueStart {
                    info_hash: hash(2),
                    class: SlotClass::Download,
                }],
                pauses: Vec::new(),
            }
        );
        assert_eq!(queue.active_class(hash(0)), Some(SlotClass::Seed));
        assert_eq!(queue.active_class(hash(1)), Some(SlotClass::Download));
        assert_eq!(queue.active_class(hash(2)), Some(SlotClass::Download));

        // Torrent 1 completes too; only one seed slot exists, so it releases
        // its download slot and waits for a seed slot without pausing torrent 2.
        let plan = queue.reconcile(&facts(&[(0, complete()), (1, complete())]));
        assert_eq!(plan.pauses, vec![hash(1)]);
        assert_eq!(plan.starts.len(), 0, "no torrent needs to start");
        assert_eq!(queue.active_class(hash(0)), Some(SlotClass::Seed));
        assert_eq!(queue.active_class(hash(1)), None);
        assert_eq!(queue.active_class(hash(2)), Some(SlotClass::Download));
        assert_eq!(queue.active_counts(), (1, 1));
    }

    #[test]
    fn shrinking_limits_releases_the_highest_queue_positions() {
        let mut queue = QueueManager::new(QueueLimits::new(3, 2)).expect("queue");
        for index in 0..4 {
            queue
                .insert(hash(index), QueueIntent::Active)
                .expect("insert");
        }
        queue.reconcile(&BTreeMap::new());
        queue
            .set_limits(QueueLimits::new(1, 1))
            .expect("new limits");
        let plan = queue.reconcile(&BTreeMap::new());
        assert_eq!(plan.pauses, vec![hash(1), hash(2)]);
        assert_eq!(queue.active_class(hash(0)), Some(SlotClass::Download));
        assert_eq!(queue.active_counts(), (1, 0));
        // Later completion of the first torrent frees the download slot for the next waiter.
        let plan = queue.reconcile(&facts(&[(0, complete())]));
        assert_eq!(
            plan.starts,
            vec![QueueStart {
                info_hash: hash(1),
                class: SlotClass::Download,
            }]
        );
    }

    #[test]
    fn failed_goal_and_paused_torrents_never_hold_slots() {
        let mut queue = QueueManager::new(QueueLimits::new(3, 3)).expect("queue");
        for index in 0..4 {
            queue
                .insert(hash(index), QueueIntent::Active)
                .expect("insert");
        }
        queue.pause(hash(1)).expect("pause");
        let failed = facts(&[(
            0,
            QueueFacts {
                failed: true,
                ..QueueFacts::default()
            },
        )]);
        let plan = queue.reconcile(&failed);
        assert_eq!(
            plan.starts,
            vec![
                QueueStart {
                    info_hash: hash(2),
                    class: SlotClass::Download,
                },
                QueueStart {
                    info_hash: hash(3),
                    class: SlotClass::Download,
                },
            ]
        );
        assert_eq!(plan.pauses.len(), 0, "no torrent needs to pause");
        // Reaching a seeding goal releases an active slot.
        let mut with_goal = failed.clone();
        with_goal.insert(
            hash(2),
            QueueFacts {
                goal_reached: true,
                ..QueueFacts::default()
            },
        );
        let plan = queue.reconcile(&with_goal);
        assert_eq!(plan.pauses, vec![hash(2)]);
        assert_eq!(plan.starts.len(), 0, "no waiting torrent is eligible");
        assert_eq!(queue.active_class(hash(2)), None);
        assert_eq!(queue.active_class(hash(0)), None);
        assert_eq!(queue.active_class(hash(1)), None);
        assert_eq!(queue.active_class(hash(3)), Some(SlotClass::Download));
    }

    #[test]
    fn reorder_requires_the_exact_set_and_rewrites_atomically() {
        let mut queue = QueueManager::new(QueueLimits::default()).expect("queue");
        for index in 0..3 {
            queue
                .insert(hash(index), QueueIntent::Active)
                .expect("insert");
        }
        let before = queue.order();
        let bad = [hash(0), hash(0), hash(1)];
        assert_eq!(
            queue.reorder(&bad),
            Err(CoreError::InvalidInput {
                field: "queue_order",
                rule: "mismatch"
            })
        );
        assert_eq!(
            queue.reorder(&[hash(0), hash(1), hash(2), hash(3)]),
            Err(CoreError::InvalidInput {
                field: "queue_order",
                rule: "mismatch"
            })
        );
        assert_eq!(queue.order(), before);
        queue
            .reorder(&[hash(2), hash(0), hash(1)])
            .expect("reorder");
        assert_eq!(queue.order(), vec![hash(2), hash(0), hash(1)]);
        assert_eq!(
            queue.insert(hash(1), QueueIntent::Active),
            Err(CoreError::TorrentExists { info_hash: hash(1) })
        );
        assert_eq!(
            queue.pause(hash(9)),
            Err(CoreError::TorrentNotFound { info_hash: hash(9) })
        );
        assert!(queue.remove(hash(0)).is_some());
        assert!(queue.remove(hash(0)).is_none());
    }

    #[derive(Debug, Clone)]
    enum Op {
        Insert(u8),
        Remove(u8),
        Pause(u8),
        Resume(u8),
        Force(u8),
        ClearForce(u8),
        Complete(u8, bool),
        Fail(u8, bool),
        Goal(u8, bool),
        SetLimits(u8, u8),
        Reorder,
        Reconcile,
    }

    fn index_strategy() -> impl Strategy<Value = u8> {
        0u8..6
    }

    fn op_strategy() -> impl Strategy<Value = Op> {
        prop_oneof![
            index_strategy().prop_map(Op::Insert),
            index_strategy().prop_map(Op::Remove),
            index_strategy().prop_map(Op::Pause),
            index_strategy().prop_map(Op::Resume),
            index_strategy().prop_map(Op::Force),
            index_strategy().prop_map(Op::ClearForce),
            (index_strategy(), any::<bool>()).prop_map(|(i, v)| Op::Complete(i, v)),
            (index_strategy(), any::<bool>()).prop_map(|(i, v)| Op::Fail(i, v)),
            (index_strategy(), any::<bool>()).prop_map(|(i, v)| Op::Goal(i, v)),
            (1u8..5, 1u8..5).prop_map(|(d, s)| Op::SetLimits(d, s)),
            Just(Op::Reorder),
            Just(Op::Reconcile),
        ]
    }

    struct Model {
        limits: QueueLimits,
        order: Vec<InfoHash>,
        facts: BTreeMap<InfoHash, QueueFacts>,
    }

    impl Model {
        fn fact(&self, info_hash: InfoHash) -> QueueFacts {
            self.facts.get(&info_hash).copied().unwrap_or_default()
        }

        fn fact_mut(&mut self, info_hash: InfoHash) -> &mut QueueFacts {
            self.facts.entry(info_hash).or_default()
        }
    }

    fn check_invariants(queue: &QueueManager, model: &Model) {
        assert_eq!(queue.order(), model.order);
        let mut active_non_forced = (0usize, 0usize);
        for entry in queue.iter() {
            let info_hash = entry.info_hash();
            let fact = model.fact(info_hash);
            let eligible =
                entry.intent() == QueueIntent::Active && !fact.failed && !fact.goal_reached;
            let class = if fact.complete {
                SlotClass::Seed
            } else {
                SlotClass::Download
            };
            if !eligible {
                assert_eq!(entry.active(), None, "ineligible torrent holds a slot");
            } else if entry.force_start() {
                assert_eq!(
                    entry.active(),
                    Some(class),
                    "force-started torrent is inactive"
                );
            }
            match entry.active() {
                Some(active_class) => {
                    assert_eq!(active_class, class, "active slot class must match facts");
                    if !entry.force_start() {
                        if active_class == SlotClass::Download {
                            active_non_forced.0 += 1;
                        } else {
                            active_non_forced.1 += 1;
                        }
                    }
                }
                None => {
                    if eligible && !entry.force_start() {
                        let (downloads, seeds) = queue.active_counts();
                        let saturated = if class == SlotClass::Download {
                            downloads >= model.limits.max_active_downloads
                        } else {
                            seeds >= model.limits.max_active_seeds
                        };
                        assert!(saturated, "eligible torrent idle while a slot is free");
                    }
                }
            }
        }
        assert!(active_non_forced.0 <= model.limits.max_active_downloads);
        assert!(active_non_forced.1 <= model.limits.max_active_seeds);
        assert_eq!(queue.active_counts(), active_non_forced);
    }

    fn active_map(queue: &QueueManager) -> BTreeMap<InfoHash, SlotClass> {
        queue
            .iter()
            .filter_map(|entry| entry.active().map(|class| (entry.info_hash(), class)))
            .collect()
    }

    fn check_limits(queue: &QueueManager, model: &Model) {
        let (downloads, seeds) = queue.active_counts();
        assert!(downloads <= model.limits.max_active_downloads);
        assert!(seeds <= model.limits.max_active_seeds);
    }

    proptest! {
        #[test]
        fn queue_rules_hold_under_arbitrary_operation_sequences(
            operations in prop::collection::vec(op_strategy(), 0..64)
        ) {
            let mut queue = QueueManager::new(QueueLimits::new(2, 2)).expect("queue");
            let mut model = Model {
                limits: QueueLimits::new(2, 2),
                order: Vec::new(),
                facts: BTreeMap::new(),
            };
            for op in operations {
                match op {
                    Op::Insert(index) => {
                        let info_hash = hash(index);
                        let result = queue.insert(info_hash, QueueIntent::Active);
                        if model.order.contains(&info_hash) {
                            let already_exists =
                                matches!(result, Err(CoreError::TorrentExists { .. }));
                            prop_assert!(already_exists);
                        } else {
                            prop_assert_eq!(result, Ok(()));
                            model.order.push(info_hash);
                        }
                    }
                    Op::Remove(index) => {
                        let info_hash = hash(index);
                        let removed = queue.remove(info_hash);
                        prop_assert_eq!(removed.is_some(), model.order.contains(&info_hash));
                        model.order.retain(|existing| *existing != info_hash);
                        model.facts.remove(&info_hash);
                    }
                    Op::Pause(index) => {
                        let info_hash = hash(index);
                        let result = queue.pause(info_hash);
                        if model.order.contains(&info_hash) {
                            prop_assert_eq!(result, Ok(()));
                        } else {
                            let not_found =
                                matches!(result, Err(CoreError::TorrentNotFound { .. }));
                            prop_assert!(not_found);
                        }
                    }
                    Op::Resume(index) => {
                        let result = queue.resume(hash(index));
                        prop_assert_eq!(result.is_ok(), model.order.contains(&hash(index)));
                    }
                    Op::Force(index) => {
                        let result = queue.force_start(hash(index));
                        prop_assert_eq!(result.is_ok(), model.order.contains(&hash(index)));
                    }
                    Op::ClearForce(index) => {
                        let result = queue.clear_force_start(hash(index));
                        prop_assert_eq!(result.is_ok(), model.order.contains(&hash(index)));
                    }
                    Op::Complete(index, value) => {
                        model.fact_mut(hash(index)).complete = value;
                    }
                    Op::Fail(index, value) => {
                        model.fact_mut(hash(index)).failed = value;
                    }
                    Op::Goal(index, value) => {
                        model.fact_mut(hash(index)).goal_reached = value;
                    }
                    Op::SetLimits(downloads, seeds) => {
                        let limits = QueueLimits::new(usize::from(downloads), usize::from(seeds));
                        prop_assert_eq!(queue.set_limits(limits), Ok(()));
                        model.limits = limits;
                    }
                    Op::Reorder => {
                        if model.order.len() > 1 {
                            model.order.rotate_left(1);
                            model.order.reverse();
                            prop_assert_eq!(queue.reorder(&model.order), Ok(()));
                        }
                    }
                    Op::Reconcile => {
                        let before = active_map(&queue);
                        let order_before = queue.order();
                        let plan = queue.reconcile(&model.facts);
                        let after = active_map(&queue);
                        let expected_pauses: Vec<InfoHash> = order_before
                            .iter()
                            .filter(|info_hash| {
                                before.contains_key(info_hash) && !after.contains_key(info_hash)
                            })
                            .copied()
                            .collect();
                        let expected_starts: Vec<QueueStart> = model
                            .order
                            .iter()
                            .filter_map(|info_hash| match (before.get(info_hash), after.get(info_hash)) {
                                (None, Some(class)) => Some(QueueStart {
                                    info_hash: *info_hash,
                                    class: *class,
                                }),
                                _ => None,
                            })
                            .collect();
                        prop_assert_eq!(plan.pauses, expected_pauses);
                        prop_assert_eq!(plan.starts, expected_starts);
                        prop_assert_eq!(queue.order(), order_before);
                        check_invariants(&queue, &model);
                        // Reconcile is idempotent.
                        let again = queue.reconcile(&model.facts);
                        prop_assert!(again.is_empty());
                        prop_assert_eq!(active_map(&queue), after);
                        check_limits(&queue, &model);
                    }
                }
            }
            let _ = queue.reconcile(&model.facts);
            check_invariants(&queue, &model);
            check_limits(&queue, &model);
        }
    }
}
