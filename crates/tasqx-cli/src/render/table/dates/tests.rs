//! The due cell.

use super::*;
use jiff::Timestamp;
use serde_json::json;

use crate::render::table::list::task_table;
use crate::render::table::row::task_row;
use crate::render::test_support::*;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// B1: `tasqx list` prints no status column, so a row the store could not
/// read would flow through the default view looking like ordinary open work.
/// The core flags it; the table has to say so, and name the way out — the
/// value cannot be corrected in place, only exported, edited and imported.
/// The overdue flag is measured against the CALLER's instant — pinned on
/// both sides of the boundary for one stored row, which the internal
/// clock read this replaces made unschedulable.
#[test]
fn the_overdue_flag_flips_at_the_callers_instant_not_the_wall_clock() {
    let t = json!({
        "short_id": 1, "urgency": 1.0, "title": "x",
        "status": "pending", "due": "2026-08-31T12:00:00Z"
    });
    let at = |s: &str| s.parse::<Timestamp>().unwrap();
    assert!(!task_row(&t, at("2026-08-31T11:59:59Z"), true).overdue);
    assert!(task_row(&t, at("2026-08-31T12:00:01Z"), true).overdue);
}

/// `due_cell`'s whole vocabulary, dated from one fixed instant.
///
/// The table is the assertion: every branch is one line, so a branch added
/// without a spelling — or a spelling changed without a reason — is visible
/// as a diff on this list rather than as a cell nobody looked at.
#[test]
fn the_due_cell_dates_a_deadline_the_way_a_reader_would() {
    // A Thursday, mid-afternoon: far enough into the day that "today" and
    // "already today" are both reachable from it.
    let now: Timestamp = "2026-09-10T15:00:00Z".parse().unwrap();
    for (iso, want) in [
        ("2026-09-10T23:59:00Z", "today 23:59"),
        ("2026-09-10T23:59:59Z", "today"),
        ("2026-09-10T09:00:00Z", "today 09:00"),
        ("2026-09-10T00:00:00Z", "today"),
        ("2026-09-11T00:00:00Z", "tomorrow"),
        ("2026-09-11T09:00:00Z", "tomorrow 09:00"),
        ("2026-09-09T00:00:00Z", "yesterday"),
        ("2026-09-08T00:00:00Z", "2d ago"),
        ("2026-07-29T00:00:00Z", "43d ago"),
        // Inside the week the weekday is the whole answer: there is
        // exactly one Sunday between here and next Thursday.
        ("2026-09-13T00:00:00Z", "Sun"),
        ("2026-09-16T09:00:00Z", "Wed"),
        // Past it, the day needs naming; the year only when it changes.
        ("2026-09-17T00:00:00Z", "17 Sep"),
        ("2026-11-04T00:00:00Z", "4 Nov"),
        ("2027-01-04T00:00:00Z", "4 Jan 27"),
    ] {
        let at: Timestamp = iso.parse().unwrap();
        assert_eq!(due_cell(at, now), want, "{iso}");
    }
}

/// The `DUE` column holds a date a reader can act on, not the instant the
/// store happens to keep.
///
/// `task_row` used to pass `s(t, "due")` through untouched, so this column
/// spent twenty cells per row on `2026-09-11T00:00:00Z` — while `TASK`, the
/// column the row is read for, was the one `TaskCols::fit` cut to its floor
/// on an 80-cell terminal. The assertion is on the SHAPE of the stamp
/// rather than on the word, so it holds whatever [`due_cell`]'s vocabulary
/// grows into.
#[test]
fn the_due_column_no_longer_prints_the_stored_instant() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let now: Timestamp = "2026-09-10T15:00:00Z".parse().unwrap();
    let out = task_table(
        &ctx,
        &json!({ "tasks": [
                task_json(1, "ship it", "work", "2026-09-11T00:00:00Z", &["t"]),
            ], "count": 1 }),
        now,
    );
    assert!(
        !out.contains("T00:00:00Z"),
        "the RFC-3339 instant is still in the table: {out:?}"
    );
    assert!(out.contains("tomorrow"), "{out:?}");
}

/// A `due` this build cannot parse is printed as it stands rather than
/// dropped — the policy `field_ts` already states for the overdue test, and
/// the one `markdown::fmt_instant` follows on the `show` card. A cell that
/// went blank instead would hide a field the store plainly holds, which is
/// the invisible-field failure D36 exists to prevent.
#[test]
fn an_unreadable_due_falls_back_to_itself() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let out = task_table(
        &ctx,
        &json!({ "tasks": [
                task_json(1, "ship it", "work", "next tuesday-ish", &["t"]),
            ], "count": 1 }),
        crate::clock::now(),
    );
    assert!(
        out.contains("next tuesday-ish"),
        "an unparseable due vanished from the table: {out:?}"
    );
}
