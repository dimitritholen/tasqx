//! A changed status, and the fields `modify` set.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::due_cell;
use crate::render::echo::card::{blocked_glyph, draw, moved, on_terminal, outcome, released, Card};
use crate::render::echo::context::{
    due_fact, est_fact, project_fact, recur_fact, urgency_fact, Weight,
};
use crate::render::echo::fact::{exact_duration, plus, quiet, tag_list, Fact};
use crate::render::echo::links::tag_set;
use crate::render::echo::Titles;
use crate::render::{field_ts, s, status_is_open, wrap_pieces};
use crate::theme::Ctx;

/// `tasqx cancel` / `tasqx reopen`. Cancelling releases dependents (D11) and
/// reopening puts them back into `blocked` (D69), each on its own line under
/// the card.
pub fn status_changed(
    ctx: &Ctx,
    verb: &str,
    result: &Value,
    task: &Value,
    titles: &Titles,
    now: Timestamp,
) -> String {
    let mut card = Card::new(task, outcome(ctx, verb));
    if !status_is_open(&s(task, "status")) {
        card.context.urgency = false;
    }
    card.below = released(ctx, result, titles);
    if let Some(a) = result.get("blocked").and_then(Value::as_array) {
        for n in a.iter().filter_map(Value::as_i64) {
            card.below.push(moved(
                ctx,
                Some(blocked_glyph(ctx)),
                n,
                Fact::role(ctx, "danger", "blocked again"),
                titles,
            ));
        }
    }
    draw(ctx, card, now)
}

/// `tasqx modify`: every field it set, bold and in `list`'s order where
/// `list` has one, then `list`'s facts it did not touch, then the rev
/// (#188: `--expected-rev` needs it).
///
/// Values come from the task as stored, not as typed, so `due:friday`
/// echoes the day it became, which is where a misread date shows.
pub fn modified(
    ctx: &Ctx,
    task: &Value,
    set: &serde_json::Map<String, Value>,
    tags: &[String],
    now: Timestamp,
) -> String {
    let mut card = Card::new(task, outcome(ctx, "modified"));
    card.context.rev = true;
    let cleared = |k: &str| set.get(k).is_some_and(Value::is_null);
    let has = |k: &str| set.get(k).is_some_and(|v| !v.is_null());
    // Each change, as a card draws it and as words for a line with no bold.
    let mut change: Vec<(Vec<Fact>, String)> = Vec::new();

    if has("priority") {
        let prio = s(task, "priority");
        change.push((
            vec![urgency_fact(ctx, task, Weight::Changed)],
            format!("priority {prio}"),
        ));
        card.context.urgency = false;
    }
    if has("project") {
        if let Some(f) = project_fact(ctx, task, Weight::Changed) {
            let words = format!("project {}", f.plain);
            change.push((vec![f], words));
        }
        card.context.project = false;
    }
    if has("due") {
        if let Some(f) = due_fact(ctx, task, now, Weight::Changed) {
            let words = f.plain.clone();
            change.push((vec![f], words));
        }
        card.context.due = false;
    }
    if !tags.is_empty() {
        // The tags this command named are bold inside the whole set, the same
        // rule every other field on this card follows. `tag.add`'s result
        // cannot say which of them were already there, so one re-added tag is
        // bold on a write that changed nothing — exactly as a `modify` that
        // sets a field to the value it already had is (D126 b).
        let all = tag_list(task, "tags");
        let words = format!("tags {}", plus(&merged(&all, tags)));
        change.push((tag_set(ctx, &all, tags, true), words));
        card.context.tags = false;
    }
    if has("estimate") {
        if let Some(f) = est_fact(ctx, task, Weight::Changed) {
            let words = f.plain.clone();
            change.push((vec![f], words));
        }
        card.context.est = false;
    }
    for (k, what) in [("scheduled", "sched"), ("wait", "wait")] {
        if let Some(at) = has(k).then(|| field_ts(task, k)).flatten() {
            let text = format!("{what} {}", due_cell(at, now));
            change.push((vec![Fact::changed(ctx, "card.strong", &text)], text));
        }
    }
    if has("recurrence") {
        if let Some(f) = recur_fact(ctx, task) {
            let text = format!("repeat {}", s(task, "recurrence"));
            change.push((vec![Fact::changed(ctx, "card.strong", &f.plain)], text));
        }
    }
    if has("remind") {
        // An offset (`-1h`) stays an offset; an instant is a day (rule 3).
        let r = s(task, "remind");
        let when = r
            .parse::<Timestamp>()
            .map_or(r.clone(), |at| due_cell(at, now));
        let text = format!("remind {when}");
        change.push((vec![Fact::changed(ctx, "card.strong", &text)], text));
    }
    if has("tracked") {
        let text = format!("tracked {}", exact_duration(ctx, &s(task, "tracked")));
        change.push((vec![Fact::changed(ctx, "card.strong", &text)], text));
    }
    let mut keys: Vec<&String> = set.keys().filter(|k| cleared(k)).collect();
    keys.sort();
    let mut cleared_words = Vec::new();
    for k in keys {
        let text = format!("{} cleared", field_label(k));
        cleared_words.push(field_label(k).to_string());
        change.push((
            vec![Fact::changed(ctx, "card.strong", &text)],
            String::new(),
        ));
        match k.as_str() {
            "project" => card.context.project = false,
            "due" => card.context.due = false,
            "estimate" => card.context.est = false,
            _ => {}
        }
    }
    if on_terminal(ctx) {
        card.lead = change.into_iter().flat_map(|(facts, _)| facts).collect();
        // The new title is line 1 already, so naming it again would say one
        // thing twice (rule 11) — but line 1's title is bold on every echo,
        // its own role, and marks nothing. `renamed` is the word that says
        // which field moved without repeating what it moved to.
        if has("title") {
            card.lead
                .insert(0, Fact::changed(ctx, "card.strong", "renamed"));
        }
    } else {
        // Off a terminal there is no bold to mark the change, so say it (the
        // old echo's `due <- …`): what it set, a new title included, and what
        // it cleared, each named once.
        let mut set_words: Vec<String> = Vec::new();
        if has("title") {
            set_words.push("title".into());
        }
        set_words.extend(change.into_iter().map(|(_, w)| w).filter(|w| !w.is_empty()));
        let mut parts = Vec::new();
        if !set_words.is_empty() {
            parts.push(format!("set {}", set_words.join(", ")));
        }
        if !cleared_words.is_empty() {
            parts.push(format!("cleared {}", cleared_words.join(", ")));
        }
        if !parts.is_empty() {
            let text = parts.join("; ");
            card.lead.push(Fact::new(text.clone(), text));
        }
    }
    draw(ctx, card, now)
}

/// The line under `modify`'s card with the title it replaced, or nothing when
/// the title is the same. Wrapped and never cut, and each line keeps the spaces
/// it ends with: it is what the user types back.
pub fn replaced_title(ctx: &Ctx, result: &Value, task: &Value) -> String {
    let old = s(result, "previous_title");
    if old.is_empty() || old == s(task, "title") {
        return String::new();
    }
    let lines = if on_terminal(ctx) {
        let words = words_with_spaces(&old).into_iter().map(|word| ("", word));
        wrap_pieces(words, ctx.cols.saturating_sub(7).max(12))
    } else {
        vec![old]
    };
    let label = quiet(ctx, "card.label", "was");
    format!("  {label}  {}\n", lines.join("\n       "))
}

/// `text` cut before each word but the first, so that the pieces together are
/// `text` again.
fn words_with_spaces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut after_space = false;
    for (i, c) in text.char_indices() {
        if after_space && !c.is_whitespace() {
            pieces.push(&text[start..i]);
            start = i;
        }
        after_space = c.is_whitespace();
    }
    pieces.push(&text[start..]);
    pieces
}

/// How a card names a field `modify` cleared: `list`'s word where it has one.
fn field_label(k: &str) -> &str {
    match k {
        "scheduled" => "sched",
        "estimate" => "est",
        "recurrence" => "repeat",
        other => other,
    }
}

/// `all` with any of `new` it lacks appended, in order.
pub(super) fn merged(all: &[String], new: &[String]) -> Vec<String> {
    let mut out = all.to_vec();
    for n in new {
        if !out.contains(n) {
            out.push(n.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests;
