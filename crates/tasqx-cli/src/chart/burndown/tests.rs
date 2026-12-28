//! The replay behind the series.

use super::*;
use jiff::civil::Date;
use serde_json::{json, Value};

use crate::chart::test_support::{anchor, ev, member, result, series_by_date};

#[test]
fn burndown_reconstructs_remaining() {
    // a: added 07-10, done 07-12  → open on 10,11 ; closed from 12
    // b: added 07-11, never closed → open from 11 onward
    let evs = vec![
        ev("add", "2026-07-10T09:00:00Z", "a"),
        ev("done", "2026-07-12T09:00:00Z", "a"),
        ev("add", "2026-07-11T09:00:00Z", "b"),
    ];
    let members = [
        member("a", (2026, 7, 10), false), // done on the 12th
        member("b", (2026, 7, 11), true),  // still open
    ];
    let series = burndown(&result(evs), &members, 5, anchor()); // 07-09..07-13
    let by: std::collections::HashMap<Date, u32> =
        series.iter().map(|p| (p.date, p.remaining)).collect();
    assert_eq!(by.get(&Date::constant(2026, 7, 9)).copied(), Some(0)); // nothing yet
    assert_eq!(by.get(&Date::constant(2026, 7, 10)).copied(), Some(1)); // a
    assert_eq!(by.get(&Date::constant(2026, 7, 11)).copied(), Some(2)); // a,b
    assert_eq!(by.get(&Date::constant(2026, 7, 12)).copied(), Some(1)); // a closed, b open
    assert_eq!(by.get(&Date::constant(2026, 7, 13)).copied(), Some(1)); // b open
}

/// D59's headline: a reopened task is open again.
///
/// The old reducer kept the EARLIEST close and had no arm for `reopen` at
/// all, so a task closed on the 11th and reopened on the 12th read as done
/// forever — on a screen a user checks precisely to find out whether the
/// pile is emptying.
#[test]
fn burndown_counts_a_reopened_task_as_open_again() {
    let by = series_by_date(
        vec![
            ev("add", "2026-07-10T09:00:00Z", "a"),
            ev("done", "2026-07-11T09:00:00Z", "a"),
            ev("reopen", "2026-07-12T09:00:00Z", "a"),
        ],
        &[member("a", (2026, 7, 10), true)],
        5, // 07-09..07-13
    );
    assert_eq!(by.get(&Date::constant(2026, 7, 9)).copied(), Some(0));
    assert_eq!(by.get(&Date::constant(2026, 7, 10)).copied(), Some(1));
    assert_eq!(by.get(&Date::constant(2026, 7, 11)).copied(), Some(0));
    assert_eq!(
        by.get(&Date::constant(2026, 7, 12)).copied(),
        Some(1),
        "the reopen must put the task back in the count"
    );
    assert_eq!(by.get(&Date::constant(2026, 7, 13)).copied(), Some(1));
}

/// Several cycles, because "first close wins" is not merely lossy once — it
/// collapses the whole tail of the series.
#[test]
fn burndown_survives_several_lifecycle_cycles() {
    let by = series_by_date(
        vec![
            ev("add", "2026-07-09T09:00:00Z", "a"),
            ev("done", "2026-07-10T09:00:00Z", "a"),
            ev("reopen", "2026-07-11T09:00:00Z", "a"),
            ev("cancel", "2026-07-12T09:00:00Z", "a"),
            ev("reopen", "2026-07-13T09:00:00Z", "a"),
        ],
        &[member("a", (2026, 7, 9), true)],
        6, // 07-08..07-13
    );
    let want = [(8, 0), (9, 1), (10, 0), (11, 1), (12, 0), (13, 1)];
    for (day, remaining) in want {
        assert_eq!(
            by.get(&Date::constant(2026, 7, day)).copied(),
            Some(remaining),
            "07-{day:02} must be {remaining}"
        );
    }
}

/// Scope is open work plus finished work, so a task somebody cancelled is
/// in neither, even when it was reopened since: the kind of close is what
/// the day is judged by, however the cancellation was written.
#[test]
fn scope_leaves_cancelled_work_out_even_after_a_reopen() {
    let at = |d: u8| format!("2026-07-{d:02}T09:00:00Z");
    let scope = |close: Value| {
        let evs = vec![
            close,
            json!({ "op": "reopen", "entity_id": "a", "entity": "task", "ts": at(17),
                    "payload": {} }),
        ];
        let members = [member("a", (2026, 7, 14), true)];
        let (open, scope) =
            burndown_with_scope(&result(evs), &members, 5, Date::constant(2026, 7, 18));
        let open: Vec<u32> = open.iter().map(|p| p.remaining).collect();
        assert_eq!(open, [1, 0, 0, 1, 1], "14 to 18 July, closed on the 15th");
        scope
    };
    let close = |op: &str, payload: Value| {
        json!({ "op": op, "entity_id": "a", "entity": "task", "ts": at(15),
                "payload": payload })
    };
    assert_eq!(scope(close("done", json!({}))), [1, 1, 1, 1, 1]);
    assert_eq!(scope(close("cancel", json!({}))), [1, 0, 0, 1, 1]);
    let modified = close("modify", json!({ "status": "cancelled" }));
    assert_eq!(scope(modified), [1, 0, 0, 1, 1]);
}

/// `event.list` answers newest first, so events that share a timestamp
/// arrive in reverse. Their ids say which came last: here a task done,
/// reopened and cancelled in one instant, which leaves the scope.
#[test]
fn events_at_one_instant_replay_in_the_order_of_their_ids() {
    let ev = |n: u8, op: &str, d: u8| {
        json!({ "id": format!("019fd213-0000-7000-8000-{n:012}"), "op": op,
                "entity": "task", "entity_id": "a", "payload": {},
                "ts": format!("2026-07-{d:02}T09:00:00Z") })
    };
    let evs = vec![
        ev(4, "reopen", 17),
        ev(3, "cancel", 15),
        ev(2, "reopen", 15),
        ev(1, "done", 15),
    ];
    let members = [member("a", (2026, 7, 14), true)];
    let (open, scope) = burndown_with_scope(&result(evs), &members, 5, Date::constant(2026, 7, 18));
    let open: Vec<u32> = open.iter().map(|p| p.remaining).collect();
    assert_eq!(open, [1, 0, 0, 1, 1]);
    assert_eq!(scope, [1, 0, 0, 1, 1]);
}

/// The intra-day rule, stated rather than left to iteration order.
///
/// The old reducer bucketed to a `Date` and then took a min over a HashMap,
/// so a task closed and reopened on the same day resolved arbitrarily. The
/// last event of the calendar day decides that day.
#[test]
fn burndown_resolves_intra_day_events_by_the_last_event_of_the_day() {
    let by = series_by_date(
        vec![
            ev("add", "2026-07-10T09:00:00Z", "a"),
            ev("done", "2026-07-11T09:00:00Z", "a"),
            ev("reopen", "2026-07-11T17:00:00Z", "a"),
        ],
        &[member("a", (2026, 7, 10), true)],
        4, // 07-10..07-13
    );
    assert_eq!(
        by.get(&Date::constant(2026, 7, 11)).copied(),
        Some(1),
        "the day's LAST event decides the day, so 07-11 ends open"
    );
    assert_eq!(by.get(&Date::constant(2026, 7, 12)).copied(), Some(1));
}

/// The clause that makes bounding the read by `from` safe (D59).
///
/// Once `event.list {from}` clips the window, a long-lived task's `add`
/// falls outside it and only the `done` survives. Without this rule the
/// series shows a task materialising from nothing already completed —
/// every day before its close reads "not yet born". It existed, and it was
/// open.
#[test]
fn burndown_counts_a_task_whose_add_fell_outside_the_window() {
    let by = series_by_date(
        vec![ev("done", "2026-07-12T09:00:00Z", "a")],
        &[member("a", (2026, 6, 1), false)],
        5, // 07-09..07-13
    );
    for day in [9, 10, 11] {
        assert_eq!(
            by.get(&Date::constant(2026, 7, day)).copied(),
            Some(1),
            "07-{day:02}: a task with no `add` in the window existed and was open"
        );
    }
    assert_eq!(by.get(&Date::constant(2026, 7, 12)).copied(), Some(0));
    assert_eq!(by.get(&Date::constant(2026, 7, 13)).copied(), Some(0));
}

/// `import` opens a task exactly as `add` does, or a restored store reads
/// as empty.
#[test]
fn burndown_counts_import_as_an_opening_event() {
    let by = series_by_date(
        vec![ev("import", "2026-07-11T09:00:00Z", "a")],
        &[member("a", (2026, 7, 11), true)],
        5, // 07-09..07-13
    );
    assert_eq!(by.get(&Date::constant(2026, 7, 10)).copied(), Some(0));
    assert_eq!(by.get(&Date::constant(2026, 7, 11)).copied(), Some(1));
    assert_eq!(by.get(&Date::constant(2026, 7, 13)).copied(), Some(1));
}

/// Replay order must come from the parsed instant, not from the `ts` string.
///
/// jiff prints a variable-length fractional second and omits it entirely
/// when zero, so `'…09:00:00.5Z'` sorts BELOW `'…09:00:00Z'` as text —
/// `'.'` is 0x2E, `'Z'` is 0x5A. Two events half a second apart therefore
/// replay backwards under a string sort, and on a day with both a close and
/// an open that inverts the day's final state.
///
/// Every other fixture in this file writes whole seconds, where text order
/// and time order agree — which is exactly why this case is needed: a string
/// sort passes all of them.
#[test]
fn burndown_orders_replay_by_instant_not_by_the_ts_string() {
    let by = series_by_date(
        vec![
            ev("add", "2026-07-09T09:00:00Z", "a"),
            // Same day, half a second apart, in the order they happened.
            ev("reopen", "2026-07-11T09:00:00Z", "a"),
            ev("done", "2026-07-11T09:00:00.5Z", "a"),
        ],
        &[member("a", (2026, 7, 9), false)],
        5, // 07-09..07-13
    );
    assert_eq!(
        by.get(&Date::constant(2026, 7, 11)).copied(),
        Some(0),
        "the `done` is half a second AFTER the `reopen`, so the day ends closed — \
         a `ts`-string sort replays them backwards and leaves it open"
    );
    assert_eq!(by.get(&Date::constant(2026, 7, 12)).copied(), Some(0));
}

/// Status-neutral ops must not move the series. Most events in a real log
/// are these, so a reducer that mistook one for a lifecycle change would be
/// wrong almost everywhere.
#[test]
fn burndown_ignores_status_neutral_ops() {
    let lifecycle = vec![
        ev("add", "2026-07-10T09:00:00Z", "a"),
        ev("done", "2026-07-12T09:00:00Z", "a"),
    ];
    let mut noisy = lifecycle.clone();
    for (op, ts) in [
        ("start", "2026-07-10T10:00:00Z"),
        ("stop", "2026-07-10T11:00:00Z"),
        ("modify", "2026-07-11T09:00:00Z"),
        ("annotation.add", "2026-07-11T10:00:00Z"),
        ("token.add", "2026-07-11T11:00:00Z"),
        ("reminded", "2026-07-13T09:00:00Z"),
    ] {
        noisy.push(ev(op, ts, "a"));
    }
    assert_eq!(
        series_by_date(lifecycle, &[member("a", (2026, 7, 10), false)], 5),
        series_by_date(noisy, &[member("a", (2026, 7, 10), false)], 5),
        "a status-neutral op must leave the series identical"
    );
}

/// The last point equals the number of members open now, by construction.
///
/// This is the invariant that was violated in the field: the dashboard's
/// header said 258 open while the burndown beside it ended at 298. No event
/// can be dated after today, so today's state is exactly `open_now` — and
/// the three paths that used to break it (an imported done task, a task
/// closed before the window, a cancel written as a `modify`) are each a
/// case below.
#[test]
fn the_last_point_equals_the_tasks_open_now() {
    let members = [
        member("a", (2026, 7, 1), true),
        member("b", (2026, 7, 1), false),
        member("c", (2026, 7, 1), false),
    ];
    // No events at all — the import case: a store restored from an export
    // has one birth per task and no history.
    let series = burndown(&result(vec![]), &members, 5, anchor());
    assert_eq!(
        series.last().unwrap().remaining,
        1,
        "with no events, today's count is the tasks open now — not the member count"
    );
    // And on every earlier day too: nothing has happened since, so nothing
    // was different.
    assert!(series.iter().all(|p| p.remaining == 1));
}

/// A task finished BEFORE the window still draws as closed.
///
/// `member_ids` comes from an unbounded `task.list` and the events from a
/// bounded `event.list {from}`, so "no events in the window" is not "no
/// events". Forwards this drew a task finished a month ago as open on every
/// day of the chart.
#[test]
fn a_task_closed_before_the_window_is_not_drawn_open() {
    let members = [
        member("old", (2026, 1, 1), false), // done long ago, event not in window
        member("live", (2026, 1, 1), true),
    ];
    let by = series_by_date(vec![], &members, 5);
    for day in 9..=13 {
        assert_eq!(
            by.get(&Date::constant(2026, 7, day)).copied(),
            Some(1),
            "07-{day:02}: only the still-open task counts"
        );
    }
}

/// A cancellation written as `task.modify {status: "cancelled"}` closes the
/// task — that is the JSON API's and MCP's only cancel path, and reading the
/// op name alone missed every one of them.
#[test]
fn a_cancel_written_as_a_modify_still_closes_the_task() {
    let mut modify = ev("modify", "2026-07-11T09:00:00Z", "a");
    modify["payload"] = serde_json::json!({ "status": "cancelled" });
    let by = series_by_date(vec![modify], &[member("a", (2026, 7, 9), false)], 5);
    assert_eq!(
        by.get(&Date::constant(2026, 7, 10)).copied(),
        Some(1),
        "open before"
    );
    assert_eq!(
        by.get(&Date::constant(2026, 7, 11)).copied(),
        Some(0),
        "closed on the day"
    );
    assert_eq!(
        by.get(&Date::constant(2026, 7, 12)).copied(),
        Some(0),
        "and after"
    );
}

/// A task created after a day was not open on it, whatever its events say.
#[test]
fn a_task_is_not_open_before_it_was_created() {
    let by = series_by_date(vec![], &[member("a", (2026, 7, 12), true)], 5);
    assert_eq!(by.get(&Date::constant(2026, 7, 11)).copied(), Some(0));
    assert_eq!(by.get(&Date::constant(2026, 7, 12)).copied(), Some(1));
    assert_eq!(by.get(&Date::constant(2026, 7, 13)).copied(), Some(1));
}

#[test]
fn burndown_scopes_to_members() {
    let evs = vec![
        ev("add", "2026-07-11T09:00:00Z", "a"),
        ev("add", "2026-07-11T09:00:00Z", "x"), // not a member
    ];
    let members = [member("a", (2026, 7, 11), true)];
    let series = burndown(&result(evs), &members, 3, anchor());
    assert_eq!(series.last().unwrap().remaining, 1);
}

/// The open series over 14 to 20 December 2026, and the scope beside it.
fn december(evs: Vec<Value>, member: Member) -> [Vec<u32>; 2] {
    let (open, scope) =
        burndown_with_scope(&result(evs), &[member], 7, Date::constant(2026, 12, 20));
    [open.iter().map(|p| p.remaining).collect(), scope]
}

/// Created on 15 December and, when `status` is done, completed on the 19th.
fn imported(status: &str) -> Member {
    let at = |s: &str| s.parse::<Timestamp>().unwrap();
    let completed = (status == "done").then(|| at("2026-12-19T10:00:00Z"));
    let today = Date::constant(2026, 12, 20);
    Member::new("a", status, at("2026-12-15T09:00:00Z"), completed, today)
}

/// #170: an import writes a birth and nothing else, so the day the task was
/// completed has to say how long it was open.
#[test]
fn an_imported_done_task_is_open_until_the_day_it_was_completed() {
    let import = ev("import", "2026-12-20T08:00:00Z", "a");
    let [open, scope] = december(vec![import], imported("done"));
    assert_eq!(open, [0, 1, 1, 1, 1, 0, 0], "14 to 20 December");
    assert_eq!(scope, [0, 1, 1, 1, 1, 1, 1]);
}

/// The log has the reopen and not the second completion: the date fills in
/// what is missing, and the days before the reopen stay what the log says.
#[test]
fn a_completion_date_fills_in_the_end_of_a_partial_history() {
    let reopen = ev("reopen", "2026-12-17T09:00:00Z", "a");
    let done = ev("done", "2026-12-16T09:00:00Z", "a");
    let [open, scope] = december(vec![done, reopen], imported("done"));
    assert_eq!(open, [0, 1, 0, 1, 1, 0, 0]);
    assert_eq!(scope, [0, 1, 1, 1, 1, 1, 1]);
}

/// The completion date dates the last close, so a store with its full
/// history, whose last `done` is that date, draws what its log says.
#[test]
fn the_completion_date_dates_the_last_close() {
    let done = ev("done", "2026-12-19T10:00:00Z", "a");
    let with_log = december(vec![done], imported("done"));
    assert_eq!(with_log, [[0, 1, 1, 1, 1, 0, 0], [0, 1, 1, 1, 1, 1, 1]]);
    // A log that lost the reopen between two closes: the later date wins.
    let early = ev("done", "2026-12-17T09:00:00Z", "a");
    let [open, _] = december(vec![early], imported("done"));
    assert_eq!(open, [0, 1, 1, 1, 1, 0, 0]);
}

/// An undo that put a cancelled task back is a reopen, and the completion an
/// import brought later still counts.
#[test]
fn an_undone_cancel_then_an_imported_completion_is_open_between_them() {
    let cancel = ev("cancel", "2026-12-16T09:00:00Z", "a");
    let mut undo = ev("undo", "2026-12-17T09:00:00Z", "a");
    undo["payload"] = json!({ "reverted_op": "cancel", "restored": { "status": "pending" } });
    let [open, _] = december(vec![cancel, undo], imported("done"));
    assert_eq!(open, [0, 1, 0, 1, 1, 0, 0]);
}

/// The undo of a start or a stop finds the task open, so no day before it says
/// closed.
#[test]
fn an_undone_start_or_stop_is_no_reopening() {
    for (op, leaves) in [("start", "pending"), ("stop", "active")] {
        let mut undo = ev("undo", "2026-12-17T09:00:00Z", "a");
        undo["payload"] = json!({ "reverted_op": op, "restored": { "status": leaves } });
        let [open, _] = december(vec![undo], imported("pending"));
        assert_eq!(open, [0, 1, 1, 1, 1, 1, 1], "{op}");
    }
}

/// A day is read from the task's own moves after it, which a window that
/// starts before the day always holds: cutting the older log changes nothing.
#[test]
fn a_window_that_cuts_the_older_log_draws_the_same_days() {
    let old_close = ev("done", "2026-12-10T09:00:00Z", "a");
    let whole = december(vec![old_close], imported("done"));
    assert_eq!(whole, december(vec![], imported("done")));
}

/// A task created after a day is in neither line on it, also when its
/// completion, dated in the future, is drawn as today.
#[test]
fn a_task_created_in_the_future_is_not_in_the_scope_before_it_exists() {
    let at = |s: &str| s.parse::<Timestamp>().unwrap();
    let (created, completed) = (at("2026-12-23T09:00:00Z"), at("2026-12-25T09:00:00Z"));
    let today = Date::constant(2026, 12, 20);
    let ahead = Member::new("a", "done", created, Some(completed), today);
    assert_eq!(december(vec![], ahead), [[0; 7], [0; 7]]);
}

/// A cancelled task has no date of its close, and a reopen erased the one a
/// done task had: neither is guessed at.
#[test]
fn a_close_without_a_date_is_not_guessed() {
    let [open, scope] = december(vec![], imported("cancelled"));
    assert_eq!([open, scope], [[0; 7], [0; 7]]);
    let reopen = ev("reopen", "2026-12-20T09:00:00Z", "a");
    let [open, _] = december(vec![reopen], imported("pending"));
    assert_eq!(open, [0, 0, 0, 0, 0, 0, 1]);
}

/// Finished before the window: closed on all of it, and never in its scope.
#[test]
fn an_import_completed_before_the_window_stays_out_of_it() {
    let members = [imported("done")];
    let january = Date::constant(2027, 1, 20);
    let (open, scope) = burndown_with_scope(&result(vec![]), &members, 7, january);
    assert!(open.iter().all(|p| p.remaining == 0));
    assert_eq!(scope, [0; 7]);
}

/// A clock that ran ahead dated the completion later than today. The task is
/// done now, so the last point still equals what the status bar counts.
#[test]
fn a_completion_dated_in_the_future_still_ends_closed_today() {
    let at = |s: &str| s.parse::<Timestamp>().unwrap();
    let (created, completed) = (at("2026-12-15T09:00:00Z"), at("2026-12-25T09:00:00Z"));
    let today = Date::constant(2026, 12, 20);
    let ahead = Member::new("a", "done", created, Some(completed), today);
    let [open, scope] = december(vec![], ahead);
    assert_eq!(open, [0, 1, 1, 1, 1, 1, 0]);
    assert_eq!(scope, [0, 1, 1, 1, 1, 1, 1]);
}
