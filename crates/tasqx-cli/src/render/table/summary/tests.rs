//! The facts above the rows.

use jiff::Timestamp;
use serde_json::json;

use crate::render::table::list::{task_table, task_table_filtered};
use crate::render::test_support::*;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// The summary line answers the questions a count cannot.
///
/// `N task(s)` was the whole trailer: a reader with the rows in front of
/// them can count them, and what they cannot see at a glance is how much of
/// the list is late, due before the day is out, running, or stuck.
#[test]
fn the_summary_names_what_the_rows_do_not_show_at_a_glance() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let now: Timestamp = "2026-09-10T15:00:00Z".parse().unwrap();
    let result = json!({ "tasks": [
            { "short_id": 1, "urgency": 9.0, "priority": "H", "title": "late one",
              "project": "work", "due": "2026-09-08T00:00:00Z", "tags": [], "status": "pending" },
            { "short_id": 2, "urgency": 8.0, "priority": "H", "title": "today one",
              "project": "work", "due": "2026-09-10T23:00:00Z", "tags": [], "status": "active" },
            { "short_id": 3, "urgency": 7.0, "priority": "M", "title": "stuck one",
              "project": "work", "due": "", "tags": [], "status": "pending", "blocked": true },
        ], "count": 3 });
    let table = task_table(&ctx, &result, now);
    let summary = table.lines().next().unwrap();
    for want in [
        "3 tasks",
        "1 overdue",
        "1 due today",
        // #1124: each carries its rail glyph, so the `*` and `B` down the
        // left edge are explained on the line above them.
        "* #2 running",
        "B 1 blocked",
    ] {
        assert!(summary.contains(want), "{want:?} missing from {summary:?}");
    }
    assert!(
        !summary.contains("task(s)"),
        "the programmer's plural survived: {summary:?}"
    );
}

/// A fact that is zero is not printed. A line that always said `0 overdue`
/// would train the reader to skip it, and then it is not there on the day
/// it says something.
#[test]
fn the_summary_prints_only_the_facts_that_are_true() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let out = task_table(
        &ctx,
        &json!({ "tasks": [task_json(1, "ordinary", "work", "", &[])], "count": 1 }),
        crate::clock::now(),
    );
    let summary = out.lines().next().unwrap();
    assert_eq!(summary.trim(), "1 task", "{summary:?}");
}

/// `list` echoes the filter it answered, on every run rather than only on
/// an empty result: `tasqx list` defaults to `@working` (`verbs::list`),
/// and a reader who cannot see which question was asked cannot tell a short
/// answer from a narrow one.
#[test]
fn the_summary_names_the_filter_that_produced_it() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let out = task_table_filtered(
        &ctx,
        &json!({ "tasks": [task_json(1, "ordinary", "work", "", &[])], "count": 1 }),
        crate::clock::now(),
        Some("project:raid +design"),
    );
    assert!(
        out.lines().next().unwrap().contains("project:raid +design"),
        "{out:?}"
    );
}
