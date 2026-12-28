//! How `tasqx history` draws its rows.

use super::*;
use serde_json::json;
use tasqx_core::Engine;

/// D389: an undone note is one row, and a full page still says that older
/// events may exist, although a row of it is left out.
#[test]
fn an_undone_note_is_one_row_and_a_full_page_keeps_its_footer() {
    let mono = crate::theme::builtin("mono").unwrap();
    let caps = crate::theme::Caps {
        depth: crate::theme::ColorDepth::Truecolor,
        ansi: false,
        unicode: true,
    };
    let ctx = Ctx::new(mono, caps).with_time_format(TimeFormat::Iso);
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "t" })).unwrap();
    e.annotation_add(&json!({ "ref": 1, "body": "wrong" }))
        .unwrap();
    e.event_revert_with(&json!({})).unwrap();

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
