//! Tasks and events into rows, groups and counts.

use serde_json::json;

use super::{
    build_sorted_with, build_with, now, project_list, rows, summary, task_list, task_row, today,
    with,
};
use crate::tui::dashboard::model::build::{build, Sources};
use crate::tui::dashboard::model::groups::Sort;
use crate::tui::dashboard::model::task::Status;

#[test]
fn the_status_bar_counts_agree_with_the_panels_below_it() {
    let tasks = task_list(vec![
        with(
            with(task_row(1, "active one"), "status", json!("active")),
            "active_since",
            json!("2026-08-05T11:00:00Z"),
        ),
        with(task_row(2, "blocked one"), "blocked", json!(true)),
        with(
            task_row(3, "overdue one"),
            "due",
            json!("2026-07-01T00:00:00Z"),
        ),
        with(
            with(task_row(4, "done recently"), "status", json!("done")),
            "completed",
            json!("2026-08-04T10:00:00Z"),
        ),
        with(
            with(task_row(5, "done long ago"), "status", json!("done")),
            "completed",
            json!("2026-01-01T10:00:00Z"),
        ),
    ]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));

    assert_eq!(d.status.open, 3, "active + blocked + overdue are open");
    assert_eq!(d.status.active, 1);
    // The header used to be counted FROM the DUE and BLOCKED panels so it
    // could not disagree with them. Those panels are gone; the rule is not,
    // and it now binds the header to the rows the one list draws.
    assert_eq!(
        d.status.overdue,
        rows(&d).iter().filter(|t| t.is_overdue(now())).count(),
        "the header may never disagree with the list under it"
    );
    assert_eq!(
        d.status.blocked,
        rows(&d).iter().filter(|t| t.blocked).count(),
        "the header may never disagree with the list under it"
    );
    assert_eq!(d.status.done_week, 1, "only the recent completion counts");
}

/// D131: bucketing by date kept a date-only deadline out of "overdue" on its
/// own day — and kept a deadline WITH a time out of it too, for the rest of
/// that day. A task due at 09:00 must be overdue at noon.
#[test]
fn a_deadline_with_a_time_earlier_today_is_overdue() {
    let tasks = task_list(vec![
        with(
            task_row(1, "due 09:00 today"),
            "due",
            json!("2026-08-05T09:00:00Z"),
        ),
        with(
            task_row(2, "due 17:00 today"),
            "due",
            json!("2026-08-05T17:00:00Z"),
        ),
        with(
            task_row(3, "due today, no time"),
            "due",
            json!("2026-08-05T00:00:00Z"),
        ),
    ]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));
    assert_eq!(
        d.status.overdue, 1,
        "only the 09:00 deadline has passed at noon"
    );
    assert_eq!(
        d.tasks.groups.iter().map(|g| g.overdue).sum::<usize>(),
        1,
        "the group headings count the same overdue the header does"
    );
}

/// A date-only `due` normalises to midnight UTC, so a bare instant comparison
/// would call a task due TODAY overdue from one second past midnight. D131
/// counts it as due by the end of its day, here and on every other surface.
#[test]
fn a_task_due_today_at_midnight_is_today_and_not_overdue() {
    let tasks = task_list(vec![
        with(
            task_row(1, "due today"),
            "due",
            json!("2026-08-05T00:00:00Z"),
        ),
        with(
            task_row(2, "due yesterday"),
            "due",
            json!("2026-08-04T00:00:00Z"),
        ),
        with(
            task_row(3, "due tomorrow"),
            "due",
            json!("2026-08-06T00:00:00Z"),
        ),
        with(
            task_row(4, "due in a week"),
            "due",
            json!("2026-08-12T00:00:00Z"),
        ),
        with(
            task_row(5, "due next month"),
            "due",
            json!("2026-09-12T00:00:00Z"),
        ),
    ]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));

    // D80 folded the four DUE buckets into a column and a sort, so the rule
    // is asserted where it now lives: what the header calls overdue, and what
    // each group counts as overdue. The horizon went with the buckets — the
    // list holds every open task, and a deadline next month is a row like any
    // other rather than one dropped for being far away.
    assert_eq!(
        d.status.overdue, 1,
        "midnight today is TODAY, not overdue — only yesterday's task is late"
    );
    let overdue: Vec<i64> = d
        .tasks
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .filter(|t| t.is_overdue(now()))
        .map(|t| t.short_id)
        .collect();
    assert_eq!(overdue, vec![2]);
    assert_eq!(
        d.tasks.total, 5,
        "every open task is in the list, however far off its deadline is"
    );
    assert_eq!(
        d.tasks.groups.iter().map(|g| g.overdue).sum::<usize>(),
        1,
        "the group headings count the same overdue the header does"
    );
}

/// `@working` excludes blocked work, and the dashboard does not inherit the
/// blind spot (D58) — but D80 changed where that shows.
///
/// The split was two panels. It is one list now, so a blocked task is IN it,
/// carrying the marker that says so, and counted in the header. That is a
/// better answer than the panel pair gave: the task the reader is stuck on
/// sits in urgency order among the work it is competing with, instead of in a
/// box below it.
#[test]
fn a_blocked_task_is_in_the_list_marked_rather_than_hidden_from_it() {
    let tasks = task_list(vec![
        with(task_row(1, "ready"), "urgency", json!(5.0)),
        with(
            with(task_row(2, "waiting"), "blocked", json!(true)),
            "urgency",
            json!(9.0),
        ),
        with(task_row(3, "backlog item"), "status", json!("backlog")),
    ]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));

    let ids: Vec<i64> = d
        .tasks
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .map(|t| t.short_id)
        .collect();
    assert!(
        ids.contains(&2),
        "the blocked task is in the list, not hidden from it: {ids:?}"
    );
    assert_eq!(
        ids.iter().filter(|i| **i == 2).count(),
        1,
        "and it is in it ONCE — being drawn twice is what the fold fixed"
    );
    assert_eq!(d.status.blocked, 1, "the header counts it");
    assert!(
        d.tasks
            .groups
            .iter()
            .flat_map(|g| &g.rows)
            .find(|t| t.short_id == 2)
            .is_some_and(|t| t.blocked),
        "and the row carries the flag the marker is drawn from"
    );
}

/// The running row's clock is THIS run's: `now` less `active_since`, and
/// nothing from the stored total (D312, #71).
///
/// It used to be `tracked`, which since D166 already includes the open
/// interval, so it said how long the task had taken in all, not how long the
/// reader has been at it now. A first run started at 11:00 read the same as a
/// task with days banked. The total is still on the row for the panels that
/// sum it.
#[test]
fn the_running_row_counts_this_run_not_the_tracked_total() {
    use crate::tui::task_row::Edge;
    let d = build_with(
        task_list(vec![task_row(1, "idle")]),
        summary(vec![]),
        project_list(vec![]),
    );
    assert!(
        rows(&d)
            .iter()
            .all(|t| !matches!(t.row.edge(), Edge::Running(_))),
        "no timer, no clock on any row"
    );

    let tasks = task_list(vec![with(
        with(
            with(task_row(1, "running"), "status", json!("active")),
            "active_since",
            json!("2026-08-05T11:00:00Z"),
        ),
        // D166: the engine's `tracked` carries the hour since 11:00 on top of
        // the 30m banked before it; the clock reads the hour alone.
        "tracked",
        json!("PT1H30M"),
    )]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));
    let running: Vec<&Edge> = rows(&d).iter().map(|t| t.row.edge()).collect();
    assert_eq!(running, vec![&Edge::Running(3600)]);
    assert_eq!(rows(&d)[0].tracked_secs, 1800 + 3600, "the total is kept");
}

/// Estimates are stored verbatim-normalised, not canonicalised, so the one
/// checked reader is the only thing that gets them right.
#[test]
fn estimates_go_through_the_shared_duration_reader() {
    for (iso, want) in [("PT3H", 10_800), ("PT90M", 5_400), ("P2D", 172_800)] {
        let tasks = task_list(vec![with(task_row(1, "estimated"), "estimate", json!(iso))]);
        let d = build_with(tasks, summary(vec![]), project_list(vec![]));
        assert_eq!(
            rows(&d)[0].estimate_secs,
            Some(want),
            "{iso} must parse through the shared reader"
        );
    }
}

/// An unrecognised status is passed through by the engine beside a flag rather
/// than refused, so a closed enum here would drop a row the store is showing
/// everyone else.
#[test]
fn an_unrecognised_status_is_carried_rather_than_dropped() {
    let tasks = task_list(vec![with(
        task_row(1, "from the future"),
        "status",
        json!("quantum"),
    )]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));
    assert_eq!(rows(&d).len(), 1, "the row must survive the mapping");
    assert_eq!(rows(&d)[0].status, Status::Other("quantum".into()));
    assert!(
        rows(&d)[0].status.is_open(),
        "an unknown status counts as open, as it does everywhere else"
    );
}

/// D19, one surface over: a ratatui cell is written to the terminal verbatim, so
/// a title from `store.import` or an MCP write tool must be sanitised at
/// construction — not at draw time, where eight panels would each have to
/// remember.
#[test]
fn a_row_sanitises_the_untrusted_text_it_is_built_from() {
    let hostile = "evil\u{1b}]0;pwned\u{7}title";
    let tasks = task_list(vec![with(
        with(task_row(1, hostile), "project", json!("proj\u{1b}[31m")),
        "tags",
        json!(["tag\u{7}bell"]),
    )]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));
    let binding = rows(&d);
    let row = binding[0];
    assert!(
        !row.title().contains('\u{1b}') && !row.title().contains('\u{7}'),
        "the title still carries control bytes: {:?}",
        row.title()
    );
    assert!(
        !row.project().unwrap().contains('\u{1b}'),
        "the project name still carries control bytes"
    );
    // Tags are deliberately not carried by the model — no panel draws them, and
    // a field the model holds without showing is a field nobody sanitises on
    // the day someone starts showing it.
}

/// The event page coming back full means the window may be incomplete, and the
/// panel has to be able to say so rather than drawing a confident wrong line.
#[test]
fn a_full_event_page_marks_the_burndown_as_truncated() {
    let events = json!({ "count": 100, "events": [] });
    let d = build(
        Sources {
            tasks: &task_list(vec![]),
            summary: &summary(vec![]),
            projects: &project_list(vec![]),
            events: &events,
            event_limit: 100,
            days: 7,
        },
        now(),
        today(),
    );
    assert!(
        d.burndown.truncated,
        "count == limit means possibly clipped"
    );

    let events = json!({ "count": 12, "events": [] });
    let d = build(
        Sources {
            tasks: &task_list(vec![]),
            summary: &summary(vec![]),
            projects: &project_list(vec![]),
            events: &events,
            event_limit: 100,
            days: 7,
        },
        now(),
        today(),
    );
    assert!(!d.burndown.truncated);
}

/// The cycle time is a MEDIAN, and the difference is not cosmetic.
///
/// One task that sat open for a year drags a mean into uselessness, and this
/// figure is read to answer "how long does this usually take". A fixture with
/// nine one-day tasks and one four-hundred-day one has a median of 1 and a mean
/// of about 41 — no reader would accept either number as a description of the
/// other.
#[test]
fn the_cycle_time_is_a_median_so_one_ancient_task_cannot_move_it() {
    let mut rows = Vec::new();
    for i in 1..=9i64 {
        rows.push(with(
            with(
                with(task_row(i, "quick"), "status", json!("done")),
                "created",
                json!("2026-08-03T12:00:00Z"),
            ),
            "completed",
            json!("2026-08-04T12:00:00Z"),
        ));
    }
    rows.push(with(
        with(
            with(task_row(10, "ancient"), "status", json!("done")),
            "created",
            json!("2025-07-01T12:00:00Z"),
        ),
        "completed",
        json!("2026-08-04T12:00:00Z"),
    ));
    let d = build_with(task_list(rows), summary(vec![]), project_list(vec![]));
    let cycle = d.pulse.cycle_days.expect("ten finished tasks have a cycle");
    assert!(
        (cycle - 1.0).abs() < 0.01,
        "the median of nine 1-day tasks and one 400-day one is 1, got {cycle}"
    );
}

/// The `touched` order is deliberately unfiltered by status: a task finished
/// four minutes ago is exactly what "where was I" means.
///
/// RECENT was a panel for this and D80 folded it into the sort. What must NOT
/// fold with it is the unfiltered part — a `touched` list of open work only
/// would answer a different question from the one the panel answered.
#[test]
fn the_touched_order_is_newest_first_and_keeps_finished_work() {
    let tasks = task_list(vec![
        with(
            task_row(1, "old"),
            "modified",
            json!("2026-08-01T09:00:00Z"),
        ),
        with(
            with(task_row(2, "just done"), "status", json!("done")),
            "modified",
            json!("2026-08-05T11:56:00Z"),
        ),
        with(
            task_row(3, "middle"),
            "modified",
            json!("2026-08-03T09:00:00Z"),
        ),
    ]);
    let d = build_sorted_with(tasks, summary(vec![]), project_list(vec![]), Sort::Touched);
    let touched = &d.tasks;
    let ids: Vec<i64> = touched
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .map(|t| t.short_id)
        .collect();
    assert_eq!(ids, vec![2, 3, 1], "newest `modified` first");
    assert_eq!(
        touched.groups[0].rows[0].status,
        Status::Done,
        "finished work belongs here"
    );
    assert_eq!(
        touched.groups.len(),
        1,
        "`touched` is a question about the store, so it is not grouped by project"
    );
}
