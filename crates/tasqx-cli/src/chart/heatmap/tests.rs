//! What a day counts, and the streaks.

use super::*;
use jiff::civil::Date;

use crate::chart::test_support::{anchor, ev, member_status, result};

#[test]
fn heatmap_counts_done_per_day() {
    let evs = vec![
        ev("done", "2026-07-13T09:00:00Z", "a"),
        ev("done", "2026-07-13T18:00:00Z", "b"), // same day => 2
        ev("done", "2026-07-10T09:00:00Z", "c"),
        ev("add", "2026-07-13T09:00:00Z", "z"), // not a completion
    ];
    let members = [
        member_status("a", (2026, 7, 1), "done"),
        member_status("b", (2026, 7, 1), "done"),
        member_status("c", (2026, 7, 1), "done"),
        member_status("z", (2026, 7, 13), "pending"),
    ];
    let days = heatmap(&result(evs), &members, 2, anchor());
    assert_eq!(days.len(), 14);
    let by: std::collections::HashMap<Date, u32> = days.iter().map(|d| (d.date, d.count)).collect();
    assert_eq!(by.get(&Date::constant(2026, 7, 13)).copied(), Some(2));
    assert_eq!(by.get(&Date::constant(2026, 7, 10)).copied(), Some(1));
    assert_eq!(by.get(&Date::constant(2026, 7, 12)).copied(), Some(0));
}

#[test]
fn streaks_computed() {
    // Completions on 11,12,13 (a 3-day run ending at anchor).
    let evs = vec![
        ev("done", "2026-07-11T09:00:00Z", "a"),
        ev("done", "2026-07-12T09:00:00Z", "b"),
        ev("done", "2026-07-13T09:00:00Z", "c"),
        ev("done", "2026-07-08T09:00:00Z", "d"), // isolated
    ];
    let members = [
        member_status("a", (2026, 7, 1), "done"),
        member_status("b", (2026, 7, 1), "done"),
        member_status("c", (2026, 7, 1), "done"),
        member_status("d", (2026, 7, 1), "done"),
    ];
    let days = heatmap(&result(evs), &members, 2, anchor());
    assert_eq!(current_streak(&days, anchor()), 3);
    assert_eq!(best_streak(&days), 3);
}

/// #164: `chart heatmap` must count a task once per its CURRENT completion,
/// not once per `done` EVENT. A task done, reopened and done again wrote
/// two `done` events for one task that is done exactly once right now —
/// the exact repro from the field (`report status` said 1 completed task,
/// `chart heatmap`/`chart throughput` said 2).
///
/// Written against the CURRENT (pre-fix) `heatmap` signature — it takes
/// only the event log, with no way to learn that "a" was reopened, so it
/// necessarily over-counts. Left in place (updated to the new signature)
/// once the fix lands, so a regression here is caught the same way.
#[test]
fn heatmap_counts_a_reopened_and_redone_task_once_not_twice() {
    let evs = vec![
        ev("done", "2026-07-11T09:00:00Z", "a"),
        ev("reopen", "2026-07-12T09:00:00Z", "a"),
        ev("done", "2026-07-13T09:00:00Z", "a"),
    ];
    let members = [member_status("a", (2026, 7, 1), "done")];
    let days = heatmap(&result(evs), &members, 2, anchor());
    let total: u32 = days.iter().map(|d| d.count).sum();
    assert_eq!(
        total, 1,
        "one task, done exactly once right now, must count once on the \
         heatmap — not once per historical `done` event"
    );
    let by: std::collections::HashMap<Date, u32> = days.iter().map(|d| (d.date, d.count)).collect();
    assert_eq!(
        by.get(&Date::constant(2026, 7, 13)).copied(),
        Some(1),
        "counted on the LATEST completion, not the superseded first one"
    );
}
