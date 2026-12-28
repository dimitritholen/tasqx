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
    several(ctx, &finished(), &changes, now())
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
fn the_heading_names_the_tags_with_their_sign() {
    let result = json!({ "tasks": [{ "short_id": 1, "title": "t", "results": [{}] }] });
    for (method, heading) in [
        ("tag.add", "tagged   1 task   +c++ +api"),
        ("tag.remove", "untagged   1 task   -c++ -api"),
    ] {
        let changes = [(method, json!({ "tags": ["c++", "api"] }))];
        let text = several(&plain(100), &result, &changes, now());
        assert_eq!(text.lines().next(), Some(heading));
    }
}

#[test]
fn a_long_list_is_cut_and_says_how_many_are_left() {
    let row = |n: i64| json!({ "short_id": n, "title": "t", "results": [{}] });
    let result = json!({ "tasks": (1..=200).map(row).collect::<Vec<_>>() });
    let text = several(&plain(100), &result, &[("task.done", json!({}))], now());
    assert!(text.starts_with("done   200 tasks\n"), "{text}");
    assert_eq!(text.lines().count(), 1 + SHOWN + 2);
    assert!(text.contains("  #20  t\n  and 180 more\n"), "{text}");
}
