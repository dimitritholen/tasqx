//! Undo names the operation, the task and what came back.

use super::*;
use serde_json::json;

use crate::render::echo::test_support::{now, plain, task, unicode};
use crate::render::echo::Titles;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// Rule 11: the tags an undo brought back are drawn once, inside the task's
/// set, not once as the change and again as `list`'s tags fact.
#[test]
fn undo_names_the_restored_tags_once() {
    let ctx = unicode(120);
    let result = json!({
        "reverted": { "op": "tag.remove" }, "short_id": 50,
        "restored": { "tags": ["blocking"] },
    });
    let mut t = task();
    t["tags"] = json!(["api", "blocking"]);
    let out = undone(&ctx, &result, &t, &Titles::new(), now());
    assert_eq!(out.matches("+blocking").count(), 1, "{out}");
    assert_eq!(out.matches("+api").count(), 1, "{out}");
}

/// D126 (h), review round 3: an undone `undep` puts a blocker back and said
/// `waits on #7 again`, leaving the reader to remember what #7 was. Every
/// other line that names another task names it; this one now does too, as a
/// detail, so a narrow terminal cuts the title rather than dropping the id
/// with it.
#[test]
fn an_undone_undep_names_the_blocker_it_put_back() {
    let t = task();
    let result = json!({
        "reverted": { "event": "e1", "op": "dependency.remove", "ts": "t" },
        "short_id": 50,
        "restored": { "depends_on": 7 },
    });
    let titles: Titles = [(7, "Review the migration plan".to_string())]
        .into_iter()
        .collect();
    let out = undone(&unicode(100), &result, &t, &titles, now());
    let line = out.lines().nth(1).expect("a second line");
    assert!(
        line.contains("waits on #7 again") && line.contains("Review the migration plan"),
        "{out}"
    );
    // Narrow: the id survives and the title is cut, not dropped with it.
    let narrow = undone(&unicode(46), &result, &t, &titles, now());
    let line = narrow.lines().nth(1).expect("a second line");
    assert!(line.contains("#7"), "the blocker's id went: {narrow}");
    assert!(
        !line.contains("Review the migration plan"),
        "nothing was cut at 46 columns: {narrow}"
    );
}

/// Off a terminal an undone untag says which tag came back.
#[test]
fn plain_undo_of_an_untag_says_which_tag_came_back() {
    let mut t = task();
    t["tags"] = json!(["docs", "urgent"]);
    let result = json!({
        "reverted": { "op": "tag.remove" }, "short_id": 50,
        "restored": { "tags": ["urgent"] },
    });
    let out = undone(&plain(100), &result, &t, &Titles::new(), now());
    assert!(
        out.lines()
            .nth(1)
            .unwrap()
            .starts_with("undid untag   +urgent back"),
        "{out}"
    );
}

/// The whole point of the line: `undo` takes no argument, so unless it names
/// the operation, the task and what came back, the user has no way to check
/// that it reversed the thing they meant. A bare "undone" is the failure.
#[test]
fn the_undo_line_names_the_operation_the_task_and_what_came_back() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "reverted": { "event": "e1", "op": "tag.remove", "ts": "2026-08-03T10:00:00Z" },
        "short_id": 42,
        "title": "Ship v1",
        "restored": { "tags": ["api", "release"] },
    });
    let out = undone(&ctx, &result, &result, &Titles::new(), crate::clock::now());
    // D126 names the operation by the verb that did it: `untag`.
    assert!(
        out.contains("undid untag"),
        "the line must name the operation that was reversed: {out:?}"
    );
    assert!(
        out.contains("#42"),
        "the line must name the task it acted on: {out:?}"
    );
    assert!(
        out.contains("Ship v1"),
        "the line must carry the title — a short_id alone is not recognizable at a \
             glance, and undo took no argument to echo back: {out:?}"
    );
    assert!(
        out.contains("+api") && out.contains("+release"),
        "the line must name what came back, or it says nothing an undo that \
             restored nothing would not also say: {out:?}"
    );
}

/// An annotation body and a tag are untrusted text — argv, `store.import`,
/// an MCP client — and this line goes straight to a terminal.
#[test]
fn undone_sanitizes_control_bytes_in_the_text_it_echoes() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "reverted": { "event": "e1", "op": "annotation.add", "ts": "t" },
        "short_id": 1,
        "title": "\u{1b}[2Jclear",
        "restored": { "annotation": "\u{1b}]0;evil\u{7}note" },
    });
    let out = undone(&ctx, &result, &result, &Titles::new(), crate::clock::now());
    assert!(
        !out.contains('\u{1b}'),
        "escape byte reached the terminal: {out:?}"
    );
    assert!(
        !out.contains('\u{7}'),
        "bell byte reached the terminal: {out:?}"
    );
}

/// The title of another task comes from the store as it is, so an escape in it
/// is not the terminal's to run.
#[test]
fn a_restored_blocker_cannot_write_to_the_terminal() {
    let result = json!({
        "reverted": { "op": "dependency.remove" }, "short_id": 50,
        "restored": { "depends_on": 7 },
    });
    let titles: Titles = [(7, "Red\u{1b}[2J\u{202e}plan".to_string())].into();
    let out = undone(&unicode(100), &result, &task(), &titles, now());
    assert!(out.contains("Red[2Jplan"), "{out:?}");
}

/// The notice is wider than most terminals. It breaks between words there, and
/// stays one line in a pipe.
#[test]
fn the_notice_about_passed_over_changes_wraps_at_words() {
    let result = json!({ "step": 41, "passed_over": 2, "changes": [{}, {}] });
    let whole = undone_step(&plain(46), &result, true);
    assert_eq!(whole.lines().count(), 1, "{whole}");
    let wrapped = undone_step(&unicode(46), &result, true);
    assert!(wrapped.lines().count() > 1, "{wrapped}");
    assert!(
        wrapped.lines().all(|l| l.chars().count() <= 46),
        "{wrapped}"
    );
    let words = |text: &str| {
        text.split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    assert_eq!(words(&wrapped), words(&whole));
}
