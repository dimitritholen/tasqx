//! `task.modify` with `move_due` (D393): the due date moves from where it is.
//!
//! A test binary of its own, because it sets `TZ` for the whole process, as
//! `local_clock.rs` does: the zone has a summer time, from 29 March 2026.

mod common;

use common::{add_with, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::Engine;

fn in_amsterdam() -> Engine {
    // SAFETY: every test of this binary writes this same value, and jiff reads
    // `TZ` through `std::env`, which takes the same lock.
    unsafe { std::env::set_var("TZ", "CET-1CEST,M3.5.0,M10.5.0/3") };
    engine()
}

fn task(e: &Engine, n: i64) -> Value {
    ok(e, "task.get", json!({ "ref": n }))
}

fn move_due(e: &Engine, n: i64, by: &str) -> Value {
    ok(
        e,
        "task.modify",
        json!({ "ref": n, "set": { "move_due": by } }),
    )
}

#[test]
fn a_day_stays_a_day_and_a_time_stays_on_the_clock() {
    let e = in_amsterdam();
    for (due, by, want) in [
        ("2026-03-27", "1w", "2026-04-03T00:00:00Z"),
        ("2026-03-27", "+3d", "2026-03-30T00:00:00Z"),
        ("2026-03-02", "-2d", "2026-02-28T00:00:00Z"),
        ("2026-03-27", "-1y", "2025-03-27T00:00:00Z"),
        // A shorter month ends earlier, as it does for a repeating task.
        ("2026-01-31", "1mo", "2026-02-28T00:00:00Z"),
        ("2026-03-31", "-1mo", "2026-02-28T00:00:00Z"),
        ("2028-02-29", "1y", "2029-02-28T00:00:00Z"),
        // The last second of a day stands for the whole of it.
        ("2026-01-31T23:59:59Z", "1mo", "2026-02-28T23:59:59Z"),
        // 17:00 before and after the clock goes forward, and back.
        ("2026-03-27 17:00", "1w", "2026-04-03T15:00:00Z"),
        ("2026-04-03 17:00", "-1W", "2026-03-27T16:00:00Z"),
        ("2026-10-24 17:00", "1d", "2026-10-25T16:00:00Z"),
        // 02:30 does not exist on that day.
        ("2026-03-28 02:30", "1d", "2026-03-29T01:30:00Z"),
        // 01:00 is midnight in UTC, and still a time and no day.
        ("2026-01-10 01:00", "1w", "2026-01-17T00:00:00.001Z"),
    ] {
        let n = add_with(&e, "t", json!({ "due": due }));
        let answer = move_due(&e, n, by);
        assert_eq!(answer["set"], json!({ "due": want }), "{due} {by}");
        assert_eq!(task(&e, n)["due"], want, "{due} {by}");
    }
}

#[test]
fn a_relative_reminder_moves_along_and_the_other_dates_stay() {
    let e = in_amsterdam();
    let n = add_with(
        &e,
        "t",
        json!({ "due": "2026-03-27", "scheduled": "2026-03-20",
                "wait": "2026-03-21", "remind": "-1h" }),
    );
    let before = task(&e, n);
    move_due(&e, n, "1w");
    let after = task(&e, n);
    for field in ["scheduled", "wait", "remind"] {
        assert_eq!(after[field], before[field], "{field}");
    }
    let set = json!({ "ref": n, "set": { "move_due": "-3w" } });
    let no = call(&e, "task.modify", set).expect_err("before the scheduled date");
    let typed = json!({ "ref": n, "set": { "due": "2026-03-13" } });
    let same = call(&e, "task.modify", typed).expect_err("the same date, typed");
    assert_eq!(no.message, same.message);
    assert_eq!(task(&e, n)["due"], after["due"]);
}

/// What reads the event back finds a date in it, so it cannot move a second time.
#[test]
fn it_is_one_step_and_the_event_has_the_date_and_not_the_offset() {
    let e = in_amsterdam();
    let days = ["2026-03-01", "2026-03-31"];
    let n = days.map(|due| add_with(&e, "t", json!({ "due": due })));
    let change = json!({ "method": "task.modify", "params": { "set": { "move_due": "1mo" } } });
    let tasks = n.map(|n| json!({ "ref": n }));
    ok(
        &e,
        "task.bulk",
        json!({ "tasks": tasks, "changes": [change] }),
    );
    let due = |e: &Engine| n.map(|n| task(e, n)["due"].as_str().unwrap()[..10].to_string());
    assert_eq!(due(&e), ["2026-04-01", "2026-04-30"]);

    let payloads = "SELECT payload FROM events WHERE op = 'modify' ORDER BY rowid";
    let mut read = e.conn().prepare(payloads).unwrap();
    let read = read.query_map([], |r| r.get::<_, String>(0)).unwrap();
    let read: Vec<Value> = read
        .map(|p| serde_json::from_str(&p.unwrap()).unwrap())
        .collect();
    let dates: Vec<_> = read.iter().map(|p| &p["due"]).collect();
    assert_eq!(dates, ["2026-04-01T00:00:00Z", "2026-04-30T00:00:00Z"]);
    assert!(read.iter().all(|p| p.get("move_due").is_none()));

    // The end of March is lost in April, so only what was stored brings it back.
    ok(&e, "event.revert", json!({}));
    assert_eq!(due(&e), days);
    ok(&e, "event.redo", json!({}));
    assert_eq!(due(&e), ["2026-04-01", "2026-04-30"]);
}

/// The end of March, moved once more, would be the end of May.
#[test]
fn redo_gives_the_same_date_and_does_not_move_twice() {
    let e = in_amsterdam();
    let n = add_with(&e, "t", json!({ "due": "2026-03-31" }));
    let due = |e: &Engine| task(e, n)["due"].as_str().unwrap()[..10].to_string();
    let set = json!({ "ref": n, "set": { "move_due": "1mo" } });
    ok(&e, "task.modify", set);
    for _ in 0..2 {
        ok(&e, "event.revert", json!({}));
        assert_eq!(due(&e), "2026-03-31");
        ok(&e, "event.redo", json!({}));
        assert_eq!(due(&e), "2026-04-30");
    }
}

#[test]
fn what_cannot_move_is_refused_and_named() {
    let e = in_amsterdam();
    let n = add_with(&e, "t", json!({ "due": "2026-03-27" }));
    for (set, says) in [
        (json!({ "move_due": "1w", "due": "friday" }), "not both"),
        (json!({ "move_due": "1w", "due": null }), "not both"),
        (json!({ "move_due": "3h" }), "days, weeks, months or years"),
        (
            json!({ "move_due": "friday" }),
            "days, weeks, months or years",
        ),
        (json!({ "move_due": "" }), "days, weeks, months or years"),
        (json!({ "move_due": 7 }), "days, weeks, months or years"),
        (json!({ "move_due": null }), "days, weeks, months or years"),
        (
            json!({ "move_due": "99999999999999999999d" }),
            "days, weeks",
        ),
        (json!({ "move_due": "8000y" }), "out of range"),
        (json!({ "duedate": "1w" }), ", move_due)"),
    ] {
        let no = call(&e, "task.modify", json!({ "ref": n, "set": set })).expect_err("no");
        assert!(no.message.contains(says), "{set}: {}", no.message);
    }
    let bare = add_with(&e, "no date", json!({}));
    let change = json!({ "method": "task.modify", "params": { "set": { "move_due": "1w" } } });
    let bulk = json!({ "tasks": [{ "ref": n }, { "ref": bare }], "changes": [change] });
    let no = call(&e, "task.bulk", bulk).expect_err("one has no date");
    let named = format!("#{bare} has no due date to move");
    assert_eq!(no.message, format!("nothing was changed: {named}"));
    let alone = json!({ "ref": bare, "set": { "move_due": "1w" } });
    let no = call(&e, "task.modify", alone).expect_err("it has no date");
    assert_eq!(no.message, named);
    assert_eq!(task(&e, n)["due"], "2026-03-27T00:00:00Z");
}
