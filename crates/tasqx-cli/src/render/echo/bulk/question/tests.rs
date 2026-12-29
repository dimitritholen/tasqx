//! The question, wide, narrow and with more tasks than fit.

use serde_json::json;

use super::*;
use crate::render::echo::test_support::{now, plain, unicode};
use crate::render::width;

const LONG: &str = "Fix the token refresh race on Android before the release";

fn asked(ctx: &Ctx, count: usize, changes: &[(&str, Value)], left: (u64, u64)) -> String {
    let results = vec![json!({ "_rev": 2, "set": { "priority": "L" } }); changes.len()];
    let rows: Vec<_> = (1..=count)
        .map(|n| json!({ "short_id": n, "title": LONG, "_rev": 1, "priority": "H", "results": results }))
        .collect();
    let found = Found {
        rows: rows.clone(),
        closed: left.0,
        unused: left.1,
        undated: 0,
        typed: Vec::new(),
    };
    question(ctx, &json!({ "tasks": rows }), changes, &found, now())
}

#[test]
fn it_shows_the_first_twenty_and_the_total_in_its_last_line() {
    let text = asked(&plain(100), 231, &[("task.done", json!({}))], (0, 0));
    assert!(text.contains("#20 ") && !text.contains("#21 "), "{text}");
    assert!(text.contains("211 more"), "{text}");
    assert_eq!(text.lines().last(), Some("Finish 231 tasks? [y/N] "));
}

#[test]
fn it_says_what_stays_out_and_what_each_task_has_now() {
    let changes = [("task.modify", json!({ "set": { "priority": "L" } }))];
    let text = asked(&plain(100), 2, &changes, (3, 1));
    for part in [
        "now H",
        "3 not open, left as they are",
        "1 number without a task",
        "new   priority L",
    ] {
        assert!(text.contains(part), "no {part}: {text}");
    }
    assert!(text.ends_with("Change 2 tasks? [y/N] "), "{text}");
    let text = asked(&plain(100), 1, &[("task.cancel", json!({}))], (0, 0));
    assert!(
        !text.contains("not open") && !text.contains("without"),
        "{text}"
    );
    assert!(text.ends_with("Cancel 1 task? [y/N] "), "{text}");
}

#[test]
fn no_line_is_wider_than_a_narrow_screen() {
    let changes = [
        ("task.modify", json!({ "set": { "priority": "L" } })),
        ("tag.add", json!({ "tags": ["urgent"] })),
    ];
    for cols in [40, 46, 60, 100] {
        let text = asked(&unicode(cols), 30, &changes, (12, 7));
        for line in text.lines() {
            assert!(width(line) <= cols, "{cols}: {line:?}");
        }
    }
}

/// The number and the date of the next one are only known once it is made.
#[test]
fn a_repeating_task_comes_back_and_gets_no_number_and_no_date_yet() {
    let next = json!({ "short_id": 9, "due": "2026-09-20T00:00:00Z" });
    let task = json!({ "short_id": 1, "title": LONG, "results": [{ "spawned": next }] });
    let found = Found {
        rows: vec![task.clone()],
        closed: 0,
        unused: 0,
        undated: 0,
        typed: Vec::new(),
    };
    let done = [("task.done", json!({}))];
    let text = question(
        &plain(140),
        &json!({ "tasks": [task] }),
        &done,
        &found,
        now(),
    );
    assert!(text.contains("comes back\n"), "{text}");
    assert!(!text.contains("#9") && !text.contains("due"), "{text}");
}

#[test]
fn a_moved_date_shows_where_each_task_goes_and_who_has_none() {
    let row = |n: i64, due: &str, new: &str| {
        json!({ "short_id": n, "title": "t", "_rev": 1, "due": due,
                "results": [{ "_rev": 2, "set": { "due": new } }] })
    };
    let rows = vec![
        row(1, "2026-10-02T00:00:00Z", "2026-10-09T00:00:00Z"),
        row(2, "2026-10-30T00:00:00Z", "2026-11-06T00:00:00Z"),
    ];
    let found = Found {
        rows: rows.clone(),
        closed: 0,
        unused: 0,
        undated: 4,
        typed: Vec::new(),
    };
    let changes = [("task.modify", json!({ "set": { "move_due": "1w" } }))];
    let text = question(
        &plain(100),
        &json!({ "tasks": rows }),
        &changes,
        &found,
        now(),
    );
    for part in [
        "#1  t   now 2 Oct, to 9 Oct",
        "#2  t   now 30 Oct, to 6 Nov",
        "4 without a due date, left as they are",
        "new   due moved 1w",
    ] {
        assert!(text.contains(part), "no {part}: {text}");
    }
}
