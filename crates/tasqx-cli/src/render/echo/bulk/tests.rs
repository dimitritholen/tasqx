//! The answer for several tasks, wide, narrow and in a pipe.

use serde_json::json;

use super::*;
use crate::render::echo::test_support::{now, plain, unicode};

fn finished() -> Value {
    json!({ "tasks": [
        { "short_id": 1, "title": "Write the report", "results": [
            { "unblocked": [12, 30], "forced": true, "blocked_by": [{ "short_id": 8 }] }] },
        { "short_id": 12, "title": "Fix token refresh race on Android", "results": [
            { "unblocked": [], "spawned": { "short_id": 31, "due": "2026-09-20T00:00:00Z" } }] },
    ]})
}

fn done(ctx: &Ctx) -> String {
    let changes = [("task.done", json!({}))];
    several(ctx, &finished(), &changes, &[], now())
}

#[test]
fn a_finished_task_says_what_it_moved_outside_the_command() {
    let text = done(&plain(100));
    assert!(text.starts_with("done   2 tasks\n"), "{text}");
    // #12 went in the same command, so it is not named as unblocked.
    assert!(
        text.contains("unblocked #30, still waited on #8\n"),
        "{text}"
    );
    assert!(text.contains("next is #31, due "), "{text}");
    assert!(text.ends_with("take it back with tasqx undo\n"), "{text}");
}

#[test]
fn a_narrow_screen_gets_the_facts_under_the_title_and_no_line_is_too_long() {
    for cols in [40, 46, 60, 100] {
        let text = done(&unicode(cols));
        for line in text.lines() {
            assert!(width(line) <= cols, "{cols}: {line:?}");
        }
        for part in ["#1 ", "#12 ", "unblocked #30", "waited on #8"] {
            assert!(text.contains(part), "{cols}: {text}");
        }
    }
    assert!(done(&unicode(46)).contains("Android\n"));
}

#[test]
fn a_changed_field_shows_what_it_was() {
    let row = |n: i64| json!({ "short_id": n, "title": "t", "results": [{ "_rev": 5, "set": { "priority": "L" } }, {}] });
    let result = json!({ "tasks": [row(1), row(2), row(3), row(4)] });
    let before = [
        json!({ "short_id": 2, "_rev": 4, "priority": null }),
        json!({ "short_id": 1, "_rev": 4, "priority": "M" }),
        json!({ "short_id": 4, "_rev": 3, "priority": "H" }),
    ];
    let changes = [
        ("task.modify", json!({ "set": { "priority": "L" } })),
        ("tag.add", json!({ "tags": ["urgent"] })),
    ];
    let text = several(&plain(100), &result, &changes, &before, now());
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines[0], "modified   4 tasks   priority L   +urgent");
    assert_eq!(lines[1], "  #1  t   was M");
    assert_eq!(lines[2], "  #2  t   was none");
    // It could not be read before the change.
    assert_eq!(lines[3], "  #3  t");
    // Somebody changed it after it was read.
    assert_eq!(lines[4], "  #4  t");
}

/// The answer of the core has no `tracked` in its `set`.
#[test]
fn a_corrected_total_shows_the_old_and_the_new_one() {
    let row = json!({ "short_id": 1, "title": "t", "results": [{ "_rev": 2, "set": {} }] });
    let result = json!({ "tasks": [row] });
    let before = [json!({ "short_id": 1, "_rev": 1, "tracked": "PT1H30M" })];
    for (asked, new) in [(json!("PT2H"), "2h"), (json!(null), "none")] {
        let changes = [("task.modify", json!({ "set": { "tracked": asked } }))];
        let text = several(&plain(100), &result, &changes, &before, now());
        assert!(text.contains(&format!("tracked {new}\n")), "{text}");
        assert!(text.contains("was 1h30\n"), "{text}");
    }
}

#[test]
fn the_heading_names_the_tags_with_their_sign() {
    let result = json!({ "tasks": [{ "short_id": 1, "title": "t", "results": [{}] }] });
    for (method, heading) in [
        ("tag.add", "tagged   1 task   +c++ +api"),
        ("tag.remove", "untagged   1 task   -c++ -api"),
    ] {
        let changes = [(method, json!({ "tags": ["c++", "api"] }))];
        let text = several(&plain(100), &result, &changes, &[], now());
        assert_eq!(text.lines().next(), Some(heading));
    }
}

#[test]
fn a_long_list_is_cut_and_says_how_many_are_left() {
    let row = |n: i64| json!({ "short_id": n, "title": "t", "results": [{}] });
    let result = json!({ "tasks": (1..=200).map(row).collect::<Vec<_>>() });
    let text = several(
        &plain(100),
        &result,
        &[("task.done", json!({}))],
        &[],
        now(),
    );
    assert!(text.starts_with("done   200 tasks\n"), "{text}");
    assert_eq!(text.lines().count(), 1 + SHOWN + 2);
    assert!(text.contains("  #20  t\n  and 180 more\n"), "{text}");

    // The tasks that were read come first, wherever the answer has them.
    let before = [json!({ "short_id": 200, "_rev": 1 })];
    let changes = [("task.modify", json!({ "set": { "priority": "L" } }))];
    let text = several(&plain(100), &result, &changes, &before, now());
    assert!(text.contains("\n  #200  t\n"), "{text}");
}
