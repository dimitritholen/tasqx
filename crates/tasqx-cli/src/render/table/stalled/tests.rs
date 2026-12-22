//! The mark of a task without progress, and the line under the table.

use super::*;
use serde_json::json;

use crate::render::table::list::task_table;
use crate::render::table::row::rail_marker;
use crate::theme::{self, Caps};

fn at(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn active(id: i64, since: Option<&str>) -> Value {
    let mut t = json!({
        "short_id": id, "urgency": 5.0, "priority": "M", "title": format!("task {id}"),
        "project": "work", "due": null, "tags": [], "status": "active", "claimed_by": null,
        "active_since": "2026-10-05T09:00:00Z"
    });
    if let Some(since) = since {
        t["stalled_since"] = json!(since);
    }
    t
}

fn listed(tasks: Vec<Value>) -> Value {
    json!({ "count": tasks.len(), "tasks": tasks })
}

#[test]
fn a_stalled_task_has_a_glyph_and_a_word_of_its_own() {
    let now = at("2026-10-08T09:30:00Z");
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(120);
    let both = listed(vec![
        active(1, None),
        active(2, Some("2026-10-05T09:00:00Z")),
    ]);
    let out = task_table(&ctx, &both, now);
    let row = |id: &str| out.lines().find(|l| l.contains(id)).unwrap().to_string();
    assert!(row("task 1").starts_with('*'), "{out}");
    assert!(row("task 2").starts_with('~'), "{out}");
    assert!(row("task 2").contains("stalled 3d"), "{out}");
    let summary = out.lines().next().unwrap();
    assert!(summary.contains("* #1 running"), "{summary}");
    assert!(summary.contains("~ #2 stalled"), "{summary}");
}

#[test]
fn the_glyph_stays_when_the_word_has_no_room() {
    let now = at("2026-10-08T09:30:00Z");
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(40);
    let one = listed(vec![active(2, Some("2026-10-05T09:00:00Z"))]);
    let out = task_table(&ctx, &one, now);
    let row = out.lines().find(|l| l.contains("task 2")).unwrap();
    assert!(row.starts_with('~'), "{out}");
}

#[test]
fn blocked_outranks_stalled_in_the_rail() {
    let mut t = active(1, Some("2026-10-05T09:00:00Z"));
    assert_eq!(rail_marker(&t, true), Some(("warn", "▷")));
    t["blocked"] = json!(true);
    assert_eq!(rail_marker(&t, true), Some(("danger", "⊘")));
}

#[test]
fn the_footer_names_the_holder_and_only_asks_about_ones_own() {
    let now = at("2026-10-08T09:30:00Z");
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(200);
    let mut own = active(1, Some("2026-10-05T09:00:00Z"));
    own["started_by"] = json!("user");
    let mut theirs = active(2, Some("2026-10-04T09:00:00Z"));
    theirs["claimed_by"] = json!("agent-b");

    let note = stalled_footer(&ctx, &listed(vec![theirs.clone(), own]), now, "user");
    let first = note.find("#1 task 1 (3 days)").expect("its own task");
    let second = note.find("#2 task 2 (4 days, claimed by agent-b). Leave it to them.");
    assert!(first < second.expect("the other holder's"), "{note}");
    assert!(note.contains("`tasqx done <ref>`"), "{note}");

    let note = stalled_footer(&ctx, &listed(vec![theirs.clone()]), now, "user");
    assert!(!note.contains("tasqx done"), "{note}");
    let note = stalled_footer(&ctx, &listed(vec![theirs]), now, "agent-b");
    assert!(
        note.contains("`tasqx stop <ref> --holder agent-b`"),
        "{note}"
    );
    assert!(!note.contains("eave it"), "{note}");
}

#[test]
fn the_footer_names_who_started_a_clock_nobody_claims() {
    let now = at("2026-10-08T09:30:00Z");
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(200);
    let mut loose = active(2, Some("2026-10-04T09:00:00Z"));
    loose["started_by"] = json!("agent-c");
    let note = stalled_footer(&ctx, &listed(vec![loose]), now, "user");
    assert!(note.contains("(4 days, started by agent-c)"), "{note}");
    assert!(note.contains("Ask whoever started it"), "{note}");
    assert!(!note.contains("tasqx stop"), "{note}");
}

#[test]
fn a_clock_with_no_record_of_its_start_is_asked_about() {
    let now = at("2026-10-08T09:30:00Z");
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(200);
    let one = listed(vec![active(2, Some("2026-10-04T09:00:00Z"))]);
    let note = stalled_footer(&ctx, &one, now, "user");
    assert!(note.contains("no record of who started it"), "{note}");
    assert!(!note.contains("tasqx stop"), "{note}");
    assert!(!note.contains("rev"), "{note}");
}

#[test]
fn a_holder_a_shell_would_change_is_not_printed_in_a_command() {
    for plain in ["agent-b", "claude@host:7/x_1.2", "é"] {
        assert!(commands(plain).own.contains(&format!("--holder {plain}`")));
    }
    let changed = [
        "actor \"double\" quote",
        "two words",
        "a\nb",
        "$HOME",
        "a`b",
        "a;b",
        "a,b",
        "a'b",
        "@splat",
        "-x",
        "/c",
    ];
    for name in changed {
        let own = commands(name).own;
        assert!(own.contains("--holder <your name>`"), "{own}");
        assert!(!own.contains(name), "{own}");
    }
    assert!(!commands("user").own.contains("--holder"));
}

#[test]
fn a_short_silence_is_the_same_number_of_seconds_in_the_mark_and_the_note() {
    let now = at("2026-10-05T09:00:45Z");
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(120);
    let one = listed(vec![active(2, Some("2026-10-05T09:00:00Z"))]);
    let out = task_table(&ctx, &one, now) + &stalled_footer(&ctx, &one, now, "user");
    assert!(out.contains("stalled 45s"), "{out}");
    assert!(out.contains("(45 seconds,"), "{out}");
}

#[test]
fn a_table_without_such_a_task_has_no_footer() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = listed(vec![active(1, None)]);
    let now = at("2026-10-08T09:30:00Z");
    assert_eq!(stalled_footer(&ctx, &result, now, "user"), "");
}

/// terminal-style.md's Contract table names the glyph the renderer draws.
#[test]
fn the_house_style_doc_names_the_glyph() {
    const DOC: &str = include_str!("../../../../../../docs/maintainers/terminal-style.md");
    let row = format!(
        "| rail, without progress | `{}` (`{}` without Unicode) |",
        stalled_glyph(true),
        stalled_glyph(false)
    );
    assert!(DOC.contains(&row), "terminal-style.md lacks: {row}");
}
