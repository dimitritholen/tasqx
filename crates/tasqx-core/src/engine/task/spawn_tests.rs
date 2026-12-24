//! The next instance of a repeating task on the calendar here (D382).

use super::*;
use crate::datetime::local_day::pinned;

const AMSTERDAM: &str = "CET-1CEST,M3.5.0,M10.5.0/3";

/// A repeating task with these dates, completed at `now`: its next dates.
fn next(rule: &str, now: &str, [due, scheduled, remind]: [&str; 3]) -> [Option<String>; 3] {
    let e = Engine::open_in_memory().unwrap();
    let mut set = json!({ "title": "R", "recurrence": rule });
    for (field, v) in [("due", due), ("scheduled", scheduled), ("remind", remind)] {
        if !v.is_empty() {
            set[field] = json!(v);
        }
    }
    let added = e.task_add(&set).unwrap();
    let id = added["id"].as_str().unwrap();
    let sql = format!("SELECT {TASK_COLS} FROM tasks WHERE id = ?1");
    let task = e.conn.query_row(&sql, params![id], map_task_row).unwrap();
    let dates = NextDates::of(&task, rule, now.parse().unwrap()).unwrap();
    [dates.due, dates.scheduled, dates.remind]
}

fn next_due(rule: &str, now: &str, due: &str) -> String {
    next(rule, now, [due, "", ""])[0].clone().unwrap()
}

/// 09:00 stays 09:00 over both days the clock changes.
#[test]
fn a_time_repeats_at_the_same_time_on_the_clock_here() {
    pinned::set(AMSTERDAM);
    // Winter to summer, and back.
    let (sat, sun) = ("2026-03-28T08:00:00Z", "2026-03-29T07:00:00Z");
    assert_eq!(next_due("daily", sat, sat), sun);
    let (sat, sun) = ("2026-10-24T07:00:00Z", "2026-10-25T08:00:00Z");
    assert_eq!(next_due("daily", sat, sat), sun);
    // The weekday is the one here: Monday 00:30 is still Sunday in UTC.
    let monday = "2026-12-20T23:30:00Z";
    assert_eq!(
        next_due("weekly on mon", monday, monday),
        "2026-12-27T23:30:00Z"
    );
}

/// Every date of the task moves by the same days, each at its own time.
#[test]
fn a_day_and_a_time_on_one_task_move_together() {
    pinned::set(AMSTERDAM);
    let due = "2026-03-28T23:59:59Z";
    let scheduled = "2026-03-28T08:00:00Z";
    let remind = "2026-03-28T07:00:00Z";
    let got = next("weekly", "2026-03-28T12:00:00Z", [due, scheduled, remind]);
    let want = [
        "2026-04-04T23:59:59Z",
        "2026-04-04T07:00:00Z",
        "2026-04-04T06:00:00Z",
    ];
    assert_eq!(got.map(Option::unwrap), want);
}

/// Eight in the evening in New York is midnight UTC in summer and not in winter:
/// it stays a time when it moves onto that second, and leaves no mark behind.
#[test]
fn a_time_stays_a_time_when_it_lands_on_midnight_utc() {
    pinned::set("EST5EDT,M3.2.0,M11.1.0");
    let winter = "2026-03-08T01:00:00Z";
    let summer = "2026-03-09T00:00:00.001Z";
    assert_eq!(next_due("daily", winter, winter), summer);
    let (summer, winter) = ("2026-11-01T00:00:00.001Z", "2026-11-02T01:00:00Z");
    assert_eq!(next_due("daily", summer, summer), winter);
}

/// Nothing is missed or doubled around the change: each occurrence that is over is
/// skipped, and the next is the first still to come.
#[test]
fn missed_times_are_skipped_up_to_now_here() {
    pinned::set(AMSTERDAM);
    let due = "2026-03-27T08:00:00Z";
    // 08:59 and 09:00 on the 29th, summer time.
    let (before, at) = ("2026-03-29T06:59:00Z", "2026-03-29T07:00:00Z");
    assert_eq!(next_due("daily", before, due), "2026-03-29T07:00:00Z");
    assert_eq!(next_due("daily", at, due), "2026-03-30T07:00:00Z");
}
