//! What hangs on a task: tags, checks, dependencies, notes and git links.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::card::{draw, outcome, Card};
use crate::render::echo::context::Context;
use crate::render::echo::fact::{plus, sid, tag_list, Fact};
use crate::render::echo::fit::{Give, MEMBER};
use crate::render::echo::modified::merged;
use crate::render::{s, san};
use crate::theme::Ctx;

/// A tag set drawn once. Where the write's result says which tags it put
/// there (`known`: an undone untag's `restored`), those are bold and the rest
/// quiet; where it cannot (`tag.add` answers with the whole set), none is bold.
/// One fact per tag, joined by a space, so a set longer than the line can
/// continue on the next one instead of running past the edge.
pub(super) fn tag_set(ctx: &Ctx, all: &[String], new: &[String], known: bool) -> Vec<Fact> {
    merged(all, new)
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let text = format!("+{t}");
            let mut f = match (known, new.contains(t)) {
                (true, true) => Fact::changed(ctx, "tag", &text),
                (true, false) => Fact::role(ctx, "muted", &text),
                (false, _) => Fact::role(ctx, "tag", &text),
            };
            if i > 0 {
                f.sep = MEMBER;
            }
            f
        })
        .collect()
}

/// Which way a `tag`/`untag` or `dep`/`undep` write went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Removed,
}

/// `tasqx tag` / `tasqx untag`. A tag names what it added inside the whole
/// set, once (rule 11); an untag names what went, and `list`'s tags fact
/// says what remains.
pub fn tag_changed(
    ctx: &Ctx,
    result: &Value,
    task: &Value,
    change: Change,
    asked: &[String],
    now: Timestamp,
) -> String {
    if change == Change::Added {
        let mut card = Card::new(task, outcome(ctx, "tagged"));
        let all = if task.get("tags").is_some() {
            tag_list(task, "tags")
        } else {
            tag_list(result, "tags")
        };
        card.lead.extend(tag_set(ctx, &all, asked, true));
        card.context.tags = false;
        return draw(ctx, card, now);
    }
    let removed = match tag_list(result, "removed") {
        r if r.is_empty() => asked.to_vec(),
        r => r,
    };
    let mut card = Card::new(task, outcome(ctx, "untagged"));
    card.lead.push(Fact::changed(ctx, "tag", &plus(&removed)));
    draw(ctx, card, now)
}

/// The first task still blocking `task`, as `task.get` reports it.
fn first_blocker(task: &Value) -> Option<(i64, String)> {
    task.get("unmet_blockers")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .map(|b| (sid(b), s(b, "title")))
}

fn blocker_title(task: &Value, id: i64) -> Option<String> {
    task.get("unmet_blockers")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find(|b| sid(b) == id))
        .map(|b| s(b, "title"))
        .filter(|t| !t.is_empty())
}

/// `tasqx check add|set|rm` (#1124): the one criterion the write touched, by the
/// position `check set` takes, and how many are passed. The whole task's card
/// was an echo of everything but the thing that changed; `show` has the rest.
/// `id` is the touched check; one that is gone (`check rm`) has no line.
pub fn check_changed(ctx: &Ctx, word: &str, task: &Value, id: &str, now: Timestamp) -> String {
    let checks = task
        .get("checks")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let passed = checks.iter().filter(|c| s(c, "state") == "passed").count();
    let mut card = Card::new(task, outcome(ctx, word));
    if let Some((i, c)) = checks.iter().enumerate().find(|(_, c)| s(c, "id") == id) {
        let mark = match s(c, "state").as_str() {
            "passed" => "[x]",
            "failed" => "[!]",
            _ => "[ ]",
        };
        card.words = Some(format!("{} {mark} {}", i + 1, san(&s(c, "body"))));
    }
    card.lead.push(Fact::role(
        ctx,
        "card.label",
        &format!("{passed}/{} passed", checks.len()),
    ));
    card.context = Context::NONE;
    draw(ctx, card, now)
}

/// `tasqx dep` / `tasqx undep`. `dep` says what the task waits on now; an
/// `undep` that leaves another blocker names it and never calls the task free.
pub fn dep_changed(
    ctx: &Ctx,
    result: &Value,
    task: &Value,
    change: Change,
    target: &str,
    now: Timestamp,
) -> String {
    let target: i64 = san(target.trim_start_matches('#')).parse().unwrap_or(0);
    let blocked = task
        .get("blocked")
        .or_else(|| result.get("blocked"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if change == Change::Added {
        // Finding #9: an edge that already existed is not a new one.
        let already = result
            .get("inserted")
            .and_then(Value::as_bool)
            .is_some_and(|inserted| !inserted);
        // Blocked BY THIS edge: the target is among the unmet blockers, or,
        // when the read-back failed and there is no such list, `blocked`
        // is all there is to go on.
        let by_target = blocked
            && (task.get("unmet_blockers").is_none() || blocker_title(task, target).is_some());
        let what = match (by_target, already) {
            (true, false) => Fact::changed(ctx, "danger", &format!("blocked by #{target}")),
            (true, true) => Fact::new(
                format!("already blocked by #{target}"),
                format!("already blocked by #{target}"),
            ),
            (false, false) => outcome(ctx, &format!("depends on #{target}")),
            (false, true) => Fact::new(
                format!("already depends on #{target}"),
                format!("already depends on #{target}"),
            ),
        };
        let mut card = Card::new(task, what);
        if let Some(t) = blocker_title(task, target) {
            card.detail.push((Fact::detail(ctx, &t), Give::Cut));
        }
        return draw(ctx, card, now);
    }
    let mut card = Card::new(task, outcome(ctx, &format!("no longer waits on #{target}")));
    if blocked {
        if let Some((id, title)) = first_blocker(task).or_else(|| {
            result
                .get("depends_on")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_i64)
                .map(|n| (n, String::new()))
        }) {
            // Not bold: it blocked before this write and still does.
            card.lead.push(Fact::role(
                ctx,
                "danger",
                &format!("still blocked by #{id}"),
            ));
            if !title.is_empty() {
                card.detail.push((Fact::detail(ctx, &title), Give::Cut));
            }
        }
    }
    draw(ctx, card, now)
}

/// `tasqx annotate`: the note, wrapped under itself, after `word` —
/// `annotated`, or `note edited` for `annotate --edit` (D165).
pub fn annotated(ctx: &Ctx, result: &Value, task: &Value, now: Timestamp, word: &str) -> String {
    let body = san(result
        .get("annotation")
        .and_then(|a| a.get("body"))
        .and_then(Value::as_str)
        .unwrap_or(""));
    let mut card = Card::new(task, outcome(ctx, word));
    card.words = Some(body);
    card.context = Context::NONE;
    draw(ctx, card, now)
}

/// `tasqx git event` (D239): what the event moved, and the note it wrote. A
/// replay says so, because "nothing happened" is the answer it was asked for.
pub fn git_event(ctx: &Ctx, result: &Value, task: &Value, now: Timestamp) -> String {
    let changed = result
        .get("changed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let word = match (changed, s(result, "transition").as_str()) {
        (false, _) => "already recorded",
        (true, "started") => "started",
        (true, "completed") => "completed",
        (true, "annotated") => "noted",
        (true, _) => "recorded",
    };
    let mut card = Card::new(task, outcome(ctx, word));
    // The note it wrote, and the reason whenever there is one, changed or not.
    let parts: Vec<String> = [s(result, "note"), s(result, "reason")]
        .into_iter()
        .filter(|t| !t.is_empty())
        .map(|t| san(&t))
        .collect();
    if !parts.is_empty() {
        card.words = Some(parts.join(" — "));
    }
    card.context = Context::NONE;
    draw(ctx, card, now)
}

/// `tasqx unannotate` (D113). The id the user typed is not echoed back, and
/// the text never is: what the line owes the reader is that it is permanent.
pub fn annotation_removed(ctx: &Ctx, task: &Value, now: Timestamp) -> String {
    let mut card = Card::new(task, outcome(ctx, "note removed"));
    card.lead.push(Fact::role(
        ctx,
        "card.label",
        "for good; undo cannot bring it back",
    ));
    card.context = Context::NONE;
    draw(ctx, card, now)
}

#[cfg(test)]
mod tests;
