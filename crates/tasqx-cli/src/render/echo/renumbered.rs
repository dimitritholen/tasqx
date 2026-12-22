//! The tasks a merge gave another number, one note each: what `import` and
//! `sync` say of it, in one set of words.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::project::note_line;
use crate::render::{day_ago, s};
use crate::theme::Ctx;

/// How many of them `sync` prints before it says how many more there are.
const SYNC_ROWS: usize = 10;

/// The `{id, from, to}` entries of an answer, none when it has no such key.
fn entries(result: &Value) -> &[Value] {
    result
        .get("renumbered")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// D177: a renumbering is a write the caller did not ask for, so it is named,
/// with both numbers and the task: by its title where the answer carries one
/// (`sync`), else by the id it kept, which is what every branch name,
/// annotation and dependency still points at.
fn words(moved: &Value) -> String {
    let number = |key: &str| moved.get(key).and_then(Value::as_i64).unwrap_or(0);
    let task = match moved.get("title") {
        Some(Value::String(_)) => format!("\"{}\"", s(moved, "title")),
        _ => s(moved, "id"),
    };
    format!(
        "renumbered: #{} is taken here, so task {task} is now #{}",
        number("from"),
        number("to"),
    )
}

/// The words for every renumbered task of a `sync` answer, for a screen that
/// can scroll them.
pub fn renumbered_words(result: &Value) -> Vec<String> {
    entries(result).iter().map(words).collect()
}

/// What `error` says under its message: a line for every task that a sync gave
/// another number and could not keep on record. Nothing for any other error.
pub(crate) fn not_kept(error: &tasqx_core::ApiError) -> String {
    let moved = error.data.as_ref().map_or(&[][..], entries);
    let lost = moved.iter().filter(|m| m["kept"] == false);
    lost.map(|m| format!("\n{}", words(m))).collect()
}

/// A note for every renumbered task, as `import` prints them.
pub(super) fn renumbered_notes(ctx: &Ctx, result: &Value) -> String {
    entries(result)
        .iter()
        .map(|moved| note_line(ctx, &words(moved)))
        .collect()
}

/// The first of them, then how many more there are and what lists them: a
/// first sync of two full stores can renumber every task of one. The status is
/// what is named, since the next sync finds nothing to renumber.
pub(super) fn renumbered_in_sync(ctx: &Ctx, result: &Value) -> String {
    let all = entries(result);
    let shown = &all[..all.len().min(SYNC_ROWS)];
    let mut out: String = shown
        .iter()
        .map(|moved| note_line(ctx, &words(moved)))
        .collect();
    let more = all.len() - shown.len();
    if more > 0 {
        let text = format!("and {more} more: `tasqx sync --status --json` lists them all");
        out.push_str(&note_line(ctx, &text));
    }
    out
}

/// The same under `sync --status`, after the day it happened: nothing when no
/// sync ever renumbered a task here.
pub(super) fn last_renumbered(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    let at = result.get("renumbered_at").and_then(Value::as_str);
    let Some(at) = at.and_then(|t| t.parse::<Timestamp>().ok()) else {
        return String::new();
    };
    let when = format!(
        "the last sync that gave tasks another number here: {}",
        day_ago(at, now)
    );
    note_line(ctx, &when) + &renumbered_in_sync(ctx, result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::echo::test_support::unicode;
    use serde_json::json;

    /// A title comes from another machine: it stays on its line and brings no
    /// escape with it.
    #[test]
    fn a_title_cannot_tear_the_note_and_none_leaves_the_id() {
        let ctx = unicode(200);
        let of = |moved: Value| renumbered_in_sync(&ctx, &json!({ "renumbered": [moved] }));
        let titled = of(json!({"id": "T", "from": 1, "to": 2, "title": "a\nb\u{1b}[31m"}));
        assert!(
            titled.contains("so task \"a b[31m\" is now #2"),
            "{titled:?}"
        );
        assert_eq!(titled.lines().count(), 1, "{titled:?}");
        let bare = of(json!({"id": "T", "from": 1, "to": 2}));
        assert!(bare.contains("so task T is now #2"), "{bare:?}");
    }

    #[test]
    fn exactly_the_rows_that_fit_say_nothing_of_more() {
        let ctx = unicode(200);
        let notes = |n: usize| {
            let all: Vec<Value> = (0..n)
                .map(|i| json!({"id": "T", "from": i, "to": i}))
                .collect();
            renumbered_in_sync(&ctx, &json!({ "renumbered": all }))
        };
        assert_eq!(notes(SYNC_ROWS).lines().count(), SYNC_ROWS);
        assert!(!notes(SYNC_ROWS).contains("more"));
        assert!(notes(SYNC_ROWS + 1).contains("and 1 more"));
        assert_eq!(notes(0), "");
    }

    /// Review round 1: a word wider than the line is broken inside it, also
    /// one of double-width characters, and nothing of it is lost.
    #[test]
    fn a_word_wider_than_the_terminal_is_broken_inside_the_line() {
        let title = "\u{6f22}".repeat(66);
        let moved = json!({"id": "T", "from": 1, "to": 2, "title": title});
        for cols in [40, 80] {
            let ctx = unicode(cols);
            let out = renumbered_in_sync(&ctx, &json!({ "renumbered": [moved] }));
            for line in out.lines() {
                assert!(crate::render::width(line) <= cols, "{cols}: {line:?}");
            }
            assert_eq!(out.matches('\u{6f22}').count(), 66, "{out}");
            assert!(out.trim_end().ends_with("is now #2"), "{out}");
        }
    }

    /// Review round 2: words that fit wrap as they always did. These lines are
    /// what the build before D349 prints; the ten Arabic pairs are ten cells
    /// joined and twenty apart, and only the first is how a note is measured.
    #[test]
    fn a_note_whose_words_all_fit_wraps_as_it_did_before() {
        let pairs = "\u{644}\u{627}".repeat(10);
        let text = format!(
            "project \"p\" kept its description here; the import's was \"{pairs} one small word after another\""
        );
        let narrow = format!(
            "note: project \"p\" kept its description\n      here; the import's was \"{pairs}\n      one small word after another\"\n"
        );
        let wide = format!(
            "note: project \"p\" kept its description here; the import's was \"{pairs} one\n      small word after another\"\n"
        );
        assert_eq!(note_line(&unicode(40), &text), narrow);
        assert_eq!(note_line(&unicode(80), &text), wide);
    }
}
