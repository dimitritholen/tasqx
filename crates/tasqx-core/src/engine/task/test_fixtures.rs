//! The stores the task tests share.

use super::*;

/// Two tasks — #2 blocked by #1 — plus one annotation and one tag. It seeds
/// no `token_usage` row: the third gated side table is covered by
/// `report_summary_sums_token_measurements_per_group` (tests/increment/reports.rs)
/// and by the `EVERYTHING.statement_count() == SNAPSHOT_QUERY_COUNT` const
/// assert in `snapshot_parts.rs`, not from here.
pub(super) fn seeded() -> Engine {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "blocker", "tags": ["shared"] }))
        .unwrap();
    e.task_add(&json!({ "title": "dependent", "tags": ["shared"] }))
        .unwrap();
    e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
        .unwrap();
    e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
        .unwrap();
    e
}

/// One task carrying `n` annotations, bodies numbered so an assertion can
/// name which ones came back.
pub(super) fn with_annotations(n: usize) -> Engine {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "long-running" })).unwrap();
    for i in 0..n {
        e.annotation_add(&json!({ "ref": 1, "body": format!("note {i}") }))
            .unwrap();
    }
    e
}

/// Stamp each `note {i}` with a hand-picked `created`, so a test can put
/// the store in the state a fast machine reaches by itself.
///
/// `crate::datetime::now` prints a jiff `Timestamp`, whose fractional second is
/// VARIABLE-LENGTH — trailing zeros trimmed, the fraction gone entirely at
/// a whole second. The stamps a test passes are what ten annotations a few hundred
/// microseconds apart genuinely look like; writing them directly is the
/// only way to reproduce it without racing a clock.
pub(super) fn stamp_annotations(e: &Engine, stamps: &[&str]) {
    for (i, ts) in stamps.iter().enumerate() {
        let n = e
            .conn
            .execute(
                "UPDATE annotations SET created = ?1 WHERE body = ?2",
                params![ts, format!("note {i}")],
            )
            .unwrap();
        assert_eq!(n, 1, "note {i} must exist exactly once to be stamped");
    }
}

/// A store file in its own temp directory, removed on drop: the brief
/// tests that need a second connection holding the write lock.
pub(super) struct BusyStore(std::path::PathBuf);

impl BusyStore {
    pub(super) fn new(tag: &str) -> BusyStore {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "tasqx-brief-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        BusyStore(dir)
    }

    pub(super) fn db(&self) -> String {
        self.0.join("tasks.db").to_string_lossy().into_owned()
    }
}

impl Drop for BusyStore {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
