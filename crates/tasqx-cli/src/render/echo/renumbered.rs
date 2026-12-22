//! The numbers a merge changed, one note each: what `import` and `sync` say of
//! them, in one set of words.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::folded::fold_words;
use crate::render::echo::project::note_line;
use crate::render::{day_ago, s};
use crate::theme::Ctx;

/// How many of them `sync` prints before it says how many more there are.
const SYNC_ROWS: usize = 10;

/// The entries an answer has under `key`, none when it has no such key.
fn entries<'a>(result: &'a Value, key: &str) -> &'a [Value] {
    result
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// D177: a renumbering is a write the caller did not ask for, so it is named,
/// with both numbers and the task: by its title where the answer carries one
/// (`sync`), else by the id it kept, which is what every branch name,
/// annotation and dependency still points at.
fn task_words(moved: &Value) -> String {
    renumbered(moved, "task", "title", "")
}

/// The same for a quick-capture note (D241), which has its own row of numbers:
/// both are said to be a note's. Its first words are its name.
fn note_words(moved: &Value) -> String {
    renumbered(moved, "note", "text", "note ")
}

/// `noun` is what moved, `name` the key its name is under, and `of` goes
/// before each number.
///
/// The number "is taken here", unless the entry says that nothing has it by now
/// (D355).
fn renumbered(moved: &Value, noun: &str, name: &str, of: &str) -> String {
    let is = if moved["taken"] == false { "was" } else { "is" };
    let number = |key: &str| moved.get(key).and_then(Value::as_i64).unwrap_or(0);
    let named = match moved.get(name) {
        Some(Value::String(_)) => format!("\"{}\"", s(moved, name)),
        _ => s(moved, "id"),
    };
    format!(
        "renumbered: {of}#{} {is} taken here, so {noun} {named} is now {of}#{}",
        number("from"),
        number("to"),
    )
}

/// Every changed number of an answer, each with its words.
fn changes(result: &Value) -> Vec<(&Value, String)> {
    let of = |key, words: fn(&Value) -> String| {
        let all = entries(result, key).iter();
        all.map(move |entry| (entry, words(entry)))
    };
    of("renumbered", task_words)
        .chain(of("notes_renumbered", note_words))
        .chain(of("deduplicated", fold_words))
        .collect()
}

/// The words for every changed number of a `sync` answer, for a screen that
/// can scroll them.
pub fn renumbered_words(result: &Value) -> Vec<String> {
    changes(result)
        .into_iter()
        .map(|(_, words)| words)
        .collect()
}

/// What `error` says under its message: a line for every number that a sync
/// changed and could not keep on record. Nothing for any other error.
pub(crate) fn not_kept(error: &tasqx_core::ApiError) -> String {
    let changed = error.data.as_ref().map(changes).unwrap_or_default();
    let lost = changed
        .iter()
        .filter(|(entry, _)| entry["kept"] == false || entry["recorded"] == false);
    lost.map(|(_, words)| format!("\n{words}")).collect()
}

/// A note for every renumbered task and quick-capture note, as `import` prints
/// them.
///
/// A number whose task the same import folded away is free again, which the
/// answer says under `deduplicated`.
pub(super) fn renumbered_notes(ctx: &Ctx, result: &Value) -> String {
    let folds = entries(result, "deduplicated");
    let task_words = |moved: &Value| {
        let mut moved = moved.clone();
        if folds.iter().any(|fold| fold["dropped"] == moved["from"]) {
            moved["taken"] = Value::Bool(false);
        }
        task_words(&moved)
    };
    let tasks = entries(result, "renumbered").iter().map(task_words);
    let notes = entries(result, "notes_renumbered").iter().map(note_words);
    tasks
        .chain(notes)
        .map(|words| note_line(ctx, &words))
        .collect()
}

/// A note for every occurrence that was folded into another copy of itself.
pub(super) fn folded_notes(ctx: &Ctx, result: &Value) -> String {
    let folds = entries(result, "deduplicated").iter().map(fold_words);
    folds.map(|words| note_line(ctx, &words)).collect()
}

/// The first of them, then how many more there are and what lists them: a
/// first sync of two full stores can renumber every task of one. The status is
/// what is named, since the next sync finds nothing to renumber.
pub(super) fn renumbered_in_sync(ctx: &Ctx, result: &Value) -> String {
    let all = renumbered_words(result);
    let shown = &all[..all.len().min(SYNC_ROWS)];
    let mut out: String = shown.iter().map(|words| note_line(ctx, words)).collect();
    let more = all.len() - shown.len();
    if more > 0 {
        let text = format!("and {more} more: `tasqx sync --status --json` lists them all");
        out.push_str(&note_line(ctx, &text));
    }
    out
}

/// The same under `sync --status`, after the day it happened: nothing when no
/// sync ever changed a number here.
pub(super) fn last_renumbered(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    let at = result.get("renumbered_at").and_then(Value::as_str);
    let Some(at) = at.and_then(|t| t.parse::<Timestamp>().ok()) else {
        return String::new();
    };
    let tasks_alone = entries(result, "renumbered").len() == changes(result).len();
    let what = if tasks_alone {
        "gave tasks another number"
    } else {
        "changed numbers"
    };
    let when = format!("the last sync that {what} here: {}", day_ago(at, now));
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
