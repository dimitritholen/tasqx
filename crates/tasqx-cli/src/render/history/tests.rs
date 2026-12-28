//! How `tasqx history` draws its rows.

use super::*;
use serde_json::json;
use tasqx_core::Engine;

fn mono() -> Ctx {
    let caps = crate::theme::Caps {
        depth: crate::theme::ColorDepth::Truecolor,
        ansi: false,
        unicode: true,
    };
    Ctx::new(crate::theme::builtin("mono").unwrap(), caps)
}

/// D389: an undone note is one row, and a full page still says that older
/// events may exist, although a row of it is left out.
#[test]
fn an_undone_note_is_one_row_and_a_full_page_keeps_its_footer() {
    let ctx = mono().with_time_format(TimeFormat::Iso);
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "t" })).unwrap();
    let note = json!({ "ref": 1, "body": "wrong" });
    tasqx_core::dispatch(&e, "annotation.add", &note).unwrap();
    tasqx_core::dispatch(&e, "event.revert", &json!({})).unwrap();

    let shown = |limit: u64| {
        let task = e.task_get(&json!({ "ref": 1 })).unwrap();
        let mut page = e
            .event_list(&json!({ "ref": task["id"], "limit": limit }))
            .unwrap();
        for event in page["events"].as_array_mut().unwrap() {
            event["ts"] = json!("2026-01-02T03:04:05Z");
            event["actor"] = Value::Null;
        }
        let now = crate::clock::now();
        history(&ctx, &task, &page, &ShortIds::new(), limit, now)
    };
    let newest = "#1  t\n\n\
        WHEN                  OP              CHANGE\n\
        2026-01-02T03:04:05Z  undo            reverted annotation.add\n\
        2026-01-02T03:04:05Z  annotation.add\n";
    let first = "2026-01-02T03:04:05Z  add             t\n";
    assert_eq!(shown(50), format!("{newest}{first}"));
    let footer = "\nthe newest 3; `--limit` shows more\n";
    assert_eq!(shown(3), format!("{newest}{footer}"));
}

/// D390: a connection's id is stored whole, and a reader needs its end only.
#[test]
fn an_actor_is_shortened_only_where_it_ends_in_a_connection_id() {
    let id = "01a2bce4-2d7a-73ae-afac-0853284893f1";
    assert_eq!(who(&format!("mcp:claude-code:{id}")), "claude-code:93f1");
    assert_eq!(who(&format!("mcp:{id}")), "mcp:93f1");
    assert_eq!(who("mcp:user"), "mcp:user");
    assert_eq!(who("user"), "user");
}

/// What `undo --list` draws of `step` at `cols`.
fn listed(cols: usize, step: Value) -> String {
    let result = json!({ "next": null, "steps": [step] });
    let now = "2026-09-24T12:00:00Z".parse().unwrap();
    steps(&mono().with_cols(cols), &result, &ShortIds::new(), 20, now)
}

/// A narrow terminal gets two lines a step, and no line wraps.
#[test]
fn a_narrow_list_of_steps_keeps_who_and_the_state() {
    let step = json!({
        "step": 12345, "ts": "2026-09-14T09:00:00Z", "state": "undone",
        "actor": "mcp:claude-code:01a2bce4-2d7a-73ae-afac-0853284893f1",
        "tasks": [{ "short_id": 1, "title": "Ship the pricing page before Friday" }],
        "events": [{ "op": "tag.add", "payload": { "added": ["web"], "tags": ["web"] } }],
    });
    for cols in [100, 80, 60, 46, 40] {
        let out = listed(cols, step.clone());
        let table = out.split("\n\n").next().unwrap();
        for line in table.lines() {
            assert!(width(line) <= cols, "{cols}: {} cells\n{out}", width(line));
        }
        assert!(table.contains("claude-code:93f1"), "{cols}:\n{out}");
        assert!(table.contains("undone"), "{cols}:\n{out}");
        assert!(table.contains("#1 Ship"), "{cols}:\n{out}");
    }
}

/// The line under the table is about the step that `undo` starts at, which need
/// not be on the page.
#[test]
fn the_line_under_the_steps_says_where_undo_starts() {
    let now = "2026-09-24T12:00:00Z".parse().unwrap();
    let line = |next: Value, why: Value| {
        let state = if why.is_null() { "undoable" } else { "refused" };
        let step = json!({ "step": 7, "state": state, "why": why });
        let result = json!({ "next": next, "steps": [step] });
        steps(&mono(), &result, &ShortIds::new(), 20, now)
    };
    let takes = line(json!(7), Value::Null);
    assert!(takes.contains("takes back step 7.\n"), "{takes}");
    let refuses = line(json!(7), json!("step 9 is in the way"));
    let said = "cannot take back step 7: step 9 is in the way\n";
    assert!(refuses.contains(said), "{refuses}");
    let far = line(json!(3), Value::Null);
    assert!(far.contains("starts at step 3"), "{far}");
    let none = line(Value::Null, Value::Null);
    assert!(none.contains("Nothing of yours is left"), "{none}");
}

/// The number of the blocker is what tells one such step from another, so a
/// narrow row does not cut it off.
#[test]
fn a_narrow_list_of_steps_keeps_the_number_of_the_blocker() {
    let blocker = "01a2bce4-2d7a-73ae-afac-0853284893f1";
    let step = json!({
        "step": 1234, "ts": "2026-09-14T09:00:00Z", "state": "undoable", "actor": "user",
        "tasks": [{ "short_id": 1, "title": "Ship the pricing page before Friday" }],
        "events": [{ "op": "dependency.remove", "payload": { "depends_on": blocker } }],
    });
    let result = json!({ "next": null, "steps": [step] });
    let ids = ShortIds::from([(blocker.to_string(), 27)]);
    let now = "2026-09-24T12:00:00Z".parse().unwrap();
    for cols in [100, 60, 46] {
        let out = steps(&mono().with_cols(cols), &result, &ids, 20, now);
        assert!(out.contains("undep on #27 "), "{cols}:\n{out}");
    }
}
