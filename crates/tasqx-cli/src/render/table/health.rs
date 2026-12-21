//! Notes on rows the store or the daemon got wrong.

use serde_json::Value;

#[cfg(test)]
use crate::render::table::row::{urgency_meter, urgency_scale};
use crate::render::{s, status_is_unrecognized};

/// The notes a task table owes its reader about rows the store could not read
/// back cleanly — one per defect, naming the offending ids and the way out.
/// Empty for a healthy store, so their presence always means something.
///
/// Shared rather than written per view, and that is the whole point of it
/// being a function. Both [`task_table`] and [`agenda_text`] now draw a
/// STATUS marker for an unrecognized status ([`status_marker`], D86) — but
/// that column is droppable exactly like `DUE` under a narrow terminal or the
/// piped fixed width ([`TaskCols::fit`]), so the one row that most needs the
/// warning can be exactly the one the width squeeze takes it from. A title cell can
/// still come out empty with no column of its own at any width. `agenda`
/// shipped as a second table over the same rows and did not carry these notes
/// at all: an unreadable status sat under `Wed 2026-08-05` looking like
/// ordinary open work, and a blank-title row drew as an empty TASK cell with
/// nothing under the table to say why — the invisible-field failure rebuilt
/// one view over, which is what a copied layout does. A third view gets them
/// by calling this; it cannot get them by remembering to.
pub(crate) fn store_health_notes(tasks: &[Value]) -> Vec<String> {
    let mut notes = Vec::new();

    // The STATUS marker (D86) can be dropped by TaskCols::fit under a narrow
    // terminal or the piped fixed width, so a row the store could not read
    // back cleanly can still sit in the default view indistinguishable from
    // ordinary open work — the invisible-field failure this project keeps rebuilding.
    let broken: Vec<String> = tasks
        .iter()
        .filter(|t| status_is_unrecognized(t))
        .map(|t| {
            format!(
                "#{} ({})",
                t.get("short_id").and_then(Value::as_i64).unwrap_or(0),
                s(t, "status")
            )
        })
        .collect();
    if !broken.is_empty() {
        // Names the offending values and the way out. It is deliberately not
        // "run tasqx modify": status is not freely settable (§10 routes every
        // transition through start/stop/done), and the correct value is the
        // user's call, not ours — export, edit that one field, import.
        notes.push(format!(
            "unrecognized status in the store: {} — `tasqx export` still works; \
             fix the status there and `tasqx import` it back",
            broken.join(", ")
        ));
    }

    // The same failure shape one field over, and the worse one: a blank title
    // renders as an EMPTY cell, so the row is not merely unlabelled in the
    // default view — it is invisible in it. D36 closed every door that could
    // write one, but a store predating D36 can already hold one, and then its
    // `tasqx export` is a document that fails its own `tasqx import`, which
    // costs the user the escape hatch D28 relies on.
    //
    // Detection rather than repair, deliberately: D28 allows repair-on-open
    // only where the correct value is KNOWABLE (D23's stale `default_project`
    // could only be cleared), and nothing here knows what the title was meant
    // to say. Guessing would overwrite the user's bytes with no undo.
    //
    // `modify` is named as the way out, unlike the status note above, because a
    // title IS freely settable — there is no reason to route the user through
    // export/edit/import for a field one command can fix.
    let blank: Vec<String> = tasks
        .iter()
        .filter(|t| s(t, "title").trim().is_empty())
        .map(|t| {
            format!(
                "#{}",
                t.get("short_id").and_then(Value::as_i64).unwrap_or(0)
            )
        })
        .collect();
    if !blank.is_empty() {
        notes.push(format!(
            "blank title in the store: {} — written before this rule existed, and an export \
             holding one will not import; fix with `tasqx modify <ref> \"<a real title>\"`",
            blank.join(", ")
        ));
    }
    notes
}

/// Gauges in `text` whose glyphs disagree with what this renderer draws at the
/// figure printed beside them, as `"<drawn> beside <figure> (renderer draws
/// <expected>)"`. One scan defines what a stale gauge is, for the guard over
/// the HTML guide's samples and the one over the manual's alike: a sample is
/// a picture of this screen, and a picture that stopped matching is a screen
/// this build cannot produce (#562).
#[cfg(test)]
pub(crate) fn gauges_disagreeing(text: &str) -> Vec<String> {
    const CELLS: [char; 4] = ['▄', '▁', '▂', '▃'];
    let chars: Vec<char> = text.chars().collect();
    let mut wrong = Vec::new();
    let mut i = 0;
    while i + 4 < chars.len() {
        let gauge: String = chars[i..i + 4].iter().collect();
        if !gauge.chars().all(|c| CELLS.contains(&c)) {
            i += 1;
            continue;
        }
        let after: String = chars[i + 4..].iter().take(12).collect();
        let figure: String = after
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if let Ok(urgency) = figure.parse::<f64>() {
            let (bar, track) = urgency_meter(urgency_scale(urgency));
            let expected = format!("{bar}{track}");
            if expected != gauge {
                wrong.push(format!(
                    "{gauge} beside {figure} (renderer draws {expected})"
                ));
            }
        }
        i += 4;
    }
    wrong
}

#[cfg(test)]
mod tests;
