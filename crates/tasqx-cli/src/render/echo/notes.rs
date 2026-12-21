//! The one-line notes a write prints under its card.

use serde_json::Value;

use crate::columns;
use crate::columns::Column;
use crate::render::echo::fact::dash;
use crate::render::{san, width};

/// The one line `done`'s `tokens_hint` becomes on a terminal (D126), on
/// stderr: its first clause and where the flags are. The "a self-report
/// already covers this task" variant asks nothing of the reader, so it prints
/// nothing. `--json` keeps core's text whole (D56).
pub fn tokens_note(hint: &str, cols: usize, unicode: bool) -> Option<String> {
    if hint.starts_with(ALREADY_COVERED) {
        return None;
    }
    let first = hint
        .split(';')
        .next()
        .unwrap_or(hint)
        .split(" — ")
        .next()
        .unwrap_or(hint)
        .trim();
    let pointer = format!("{}tasqx done --help names the flags", dash(unicode));
    Some(fit_note(&format!("note: {first}"), &pointer, cols))
}

/// The one line `done`'s `checks_hint` becomes on a terminal (D138), on stderr
/// beside the other two notes and by the same rule: its first clause, then
/// where to look. `--json` keeps core's text whole (D56).
///
/// Core emits this key ONLY when a criterion is still open, so every hint that
/// arrives here has something to say.
pub fn checks_note(hint: &str, cols: usize, unicode: bool) -> Option<String> {
    let first = hint.split(';').next().unwrap_or(hint).trim();
    let pointer = format!("{}tasqx check --help", dash(unicode));
    Some(fit_note(&format!("note: {first}"), &pointer, cols))
}

/// The one line `done`'s `budget_hint` becomes on a terminal (D139), on
/// stderr beside [`tokens_note`] and by the same rule: its first clause, then
/// where to look. `--json` keeps core's text whole (D56).
///
/// Unlike the tokens hint there is no silent variant: core emits this key ONLY
/// on an overrun, so every hint that arrives here has something to say.
pub fn budget_note(hint: &str, cols: usize, unicode: bool) -> Option<String> {
    let first = hint.split(" (").next().unwrap_or(hint).trim();
    let pointer = format!("{}nothing was blocked", dash(unicode));
    Some(fit_note(&format!("note: {first}"), &pointer, cols))
}

/// The one line `done`'s `forced: true` becomes on a terminal (D150), on
/// stderr beside the other two notes and by the same rule: which blockers
/// were overridden, then what became of the completion. `--json` keeps the
/// response whole (D56).
///
/// Core sets `forced` and `blocked_by` together ONLY when `--force`
/// completed a task over open blockers, so every call here has something to
/// say.
pub fn forced_note(blocked_by: &[i64], cols: usize, unicode: bool) -> Option<String> {
    if blocked_by.is_empty() {
        return None;
    }
    let ids = blocked_by
        .iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let pointer = format!("{}recorded as a forced completion", dash(unicode));
    Some(fit_note(
        &format!("note: completed while blocked by {ids}"),
        &pointer,
        cols,
    ))
}

/// A note and its pointer, the pointer dropped whole when the two do not
/// fit: two columns through `columns::fit`, the pointer's own separator in
/// its width, so a note gives way by the same rule a card's line does.
fn fit_note(note: &str, pointer: &str, cols: usize) -> String {
    let (n, p) = (width(note), width(pointer));
    let widths = columns::fit(
        &[
            Column::fixed(n),
            Column::drops(
                p.saturating_sub(columns::GAP),
                p.saturating_sub(columns::GAP),
            ),
        ],
        cols,
    );
    if widths[1] > 0 {
        format!("{note}{pointer}")
    } else {
        note.to_string()
    }
}

/// The lines an add's `similar` becomes on a terminal (D237), one per
/// candidate, on stderr beside the other notes: a task by its short id, a
/// doc by its id; or one line saying the check could not run, when
/// `similar_skipped` says so. `--json` carries both fields itself.
pub fn similar_notes(result: &Value) -> Vec<String> {
    if result.get("similar_skipped").and_then(Value::as_bool) == Some(true) {
        return vec!["note: the duplicate check could not run; the add went ahead".to_string()];
    }
    let Some(list) = result.get("similar").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .map(|s| {
            let what = match s.get("short_id").and_then(Value::as_i64) {
                Some(n) => format!("open task #{n}"),
                None => format!("doc {}", san(s["id"].as_str().unwrap_or("?"))),
            };
            format!(
                "note: looks like {what} \"{}\" (similarity {})",
                san(s["title"].as_str().unwrap_or("")),
                s["similarity"]
            )
        })
        .collect()
}

/// How core's hint opens when there is nothing for the reader to do. Pinned
/// against core by `the_token_note_tracks_cores_hint_wording`.
pub(crate) const ALREADY_COVERED: &str = "a self-report already covers";

/// `tasqx export`'s note, on stderr because stdout IS the document.
pub fn export_note(dropped: i64, cols: usize, unicode: bool) -> String {
    let what = if dropped == 1 {
        "1 dependency points outside the export, left out".to_string()
    } else {
        format!("{dropped} dependencies point outside the export, left out")
    };
    let them = if dropped == 1 { "it" } else { "them" };
    let pointer = format!("{}widen the filter to keep {them}", dash(unicode));
    fit_note(&format!("note: {what}"), &pointer, cols)
}

#[cfg(test)]
mod tests;
