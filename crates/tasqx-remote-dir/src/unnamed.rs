//! What this computer knows of the snapshots in the folder: which ones it has
//! merged, and since when nothing names the others (D361).
//!
//! A cloud client can deliver another computer's snapshot before the copy of
//! HEAD that names it. That snapshot looks like one that nothing needs any
//! more. The times of the file do not tell them apart: they can be when it was
//! made or when it arrived, by the clock of either computer. So the days are
//! counted here, and only those on which a push found the snapshot unnamed. A
//! computer that was off for a month has seen nothing in that month.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::write_atomic;

/// In the state dir.
const FILE: &str = "unnamed.json";

/// On how many days after the first a snapshot is found unnamed before it goes.
const DAYS: u32 = 7;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Known {
    /// A push from here merged it, so what is in it is in a later snapshot.
    Merged,
    /// Nothing named it on `days` days after the first, up to day `last`.
    Unnamed { days: u32, last: u64 },
}

#[derive(Serialize, Deserialize)]
pub(super) struct Notes {
    /// The folder they are about.
    root: PathBuf,
    snapshots: BTreeMap<String, Known>,
}

impl Notes {
    /// The notes about `root`. Without them, or with those of another folder,
    /// nothing is known, and then every snapshot is new.
    pub(super) fn load(state: &Path, root: &Path) -> Self {
        std::fs::read(state.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .filter(|notes: &Self| notes.root == root)
            .unwrap_or_else(|| Self {
                root: root.to_path_buf(),
                snapshots: BTreeMap::new(),
            })
    }

    pub(super) fn save(&self, state: &Path) -> Result<(), String> {
        write_atomic(
            &state.join(FILE),
            serde_json::json!(self).to_string().as_bytes(),
            true,
        )
    }

    pub(super) fn merged(&mut self, hash: &str) {
        self.snapshots.insert(hash.to_string(), Known::Merged);
    }

    /// `hash` is named: when that ends, its days start again.
    pub(super) fn named(&mut self, hash: &str) {
        if let Some(Known::Unnamed { .. }) = self.snapshots.get(hash) {
            self.snapshots.remove(hash);
        }
    }

    /// Whether `hash`, which nothing names on day `today`, can go.
    pub(super) fn can_go(&mut self, hash: &str, today: u64) -> bool {
        let new = Known::Unnamed {
            days: 0,
            last: today,
        };
        match self.snapshots.entry(hash.to_string()).or_insert(new) {
            Known::Merged => true,
            Known::Unnamed { days, last } => {
                // A clock that was put back adds no day.
                *days += u32::from(today > *last);
                *last = today;
                *days >= DAYS
            }
        }
    }

    /// Forget the snapshots that are not in the folder any more.
    pub(super) fn keep_only(&mut self, present: &BTreeSet<String>) {
        self.snapshots.retain(|hash, _| present.contains(hash));
    }
}

#[cfg(test)]
mod tests {
    use tasqx_scratch as _;

    use super::*;

    fn notes() -> Notes {
        Notes::load(Path::new("no such folder"), Path::new("remote"))
    }

    #[test]
    fn a_day_counts_once_and_only_when_a_push_saw_it() {
        let mut notes = notes();
        // Twice on one day, and then the computer is off for a year.
        for today in [100, 100, 465, 465, 466, 467, 468, 469, 470] {
            assert!(!notes.can_go("a", today), "day {today}");
        }
        assert!(notes.can_go("a", 471));
    }

    #[test]
    fn a_clock_that_jumps_ahead_and_back_adds_one_day() {
        let mut notes = notes();
        for today in [100, 9000, 101, 101, 102, 103, 104, 105] {
            assert!(!notes.can_go("a", today), "day {today}");
        }
        assert!(!notes.can_go("a", 106));
        assert!(notes.can_go("a", 107));
    }

    #[test]
    fn a_snapshot_that_was_named_again_starts_from_the_first_day() {
        let mut notes = notes();
        for today in 100..107 {
            assert!(!notes.can_go("a", today));
        }
        notes.named("a");
        assert!(!notes.can_go("a", 107));
    }

    #[test]
    fn a_merged_snapshot_can_go_at_once_also_after_it_was_named() {
        let mut notes = notes();
        notes.merged("a");
        notes.named("a");
        assert!(notes.can_go("a", 100));
    }
}
