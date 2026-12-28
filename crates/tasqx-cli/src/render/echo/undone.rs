//! What `undo` put back.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::card::{draw, on_terminal, outcome, Card};
use crate::render::echo::context::{Context, Weight};
use crate::render::echo::fact::{plus, running_for, tag_list, Fact};
use crate::render::echo::fit::Give;
use crate::render::echo::lifecycle::tracked_fact;
use crate::render::echo::links::tag_set;
use crate::render::echo::Titles;
use crate::render::reports::token_counts::figures_of;
use crate::render::{field_ts, s, san, wrap_words};
use crate::theme::Ctx;

/// One change that `tasqx undo` took back. Names the operation and what came
/// back, because this line is the reader's only check that undo reversed the
/// thing they meant. The line is driven by the reverted op, not
/// by which keys `restored` carries; an op this build has no words for still
/// prints its `restored` object rather than nothing.
pub fn undone(ctx: &Ctx, result: &Value, task: &Value, titles: &Titles, now: Timestamp) -> String {
    let op = result
        .get("reverted")
        .and_then(|r| r.get("op"))
        .and_then(Value::as_str)
        .unwrap_or("?");
    let restored = result.get("restored").cloned().unwrap_or(Value::Null);
    let mut card = Card::new(task, outcome(ctx, &format!("undid {}", san(verb_of(op)))));
    match op {
        "add" => say_add(ctx, &mut card, task),
        "start" => card.lead.push(outcome(ctx, &no_time(&restored))),
        "stop" => {
            // `▶` in the rail says it is running again (rule 11); what the
            // reader cannot see is since when. `restored.tracked` is the
            // interval put back on the clock, not the task's total, so it is
            // not printed as `tracked`.
            if let Some(since) = field_ts(&restored, "interval_started") {
                card.lead.extend(running_for(ctx, since, now));
            }
        }
        "tag.remove" => {
            // The set once, the tags that came back bold (rule 11: not the
            // restored tags and then `list`'s tags fact holding them again).
            let back = tag_list(&restored, "tags");
            let all = if task.get("tags").is_some() {
                tag_list(task, "tags")
            } else {
                back.clone()
            };
            if on_terminal(ctx) {
                card.lead.extend(tag_set(ctx, &all, &back, true));
            } else {
                // No bold off a terminal: say which came back.
                let text = format!("{} back", plus(&back));
                card.lead.push(Fact::new(text.clone(), text));
            }
            card.context.tags = false;
        }
        "dependency.remove" => {
            let n = restored["depends_on"].as_i64().unwrap_or(0);
            card.lead
                .push(outcome(ctx, &format!("waits on #{n} again")));
            // Which blocker, by name: `waits on #7 again` asks the reader to
            // remember what #7 was, and every other line that names another
            // task names it (D126 h). It is a detail, so a narrow terminal
            // cuts it rather than dropping the id with it.
            if let Some(title) = titles.get(&n).filter(|t| !t.is_empty()) {
                card.detail.push((Fact::detail(ctx, title), Give::Cut));
            }
        }
        "adjust_tracked" => {
            // What came off again is the correction; the total is the card's.
            let est = s(task, "estimate");
            if let Some(f) = tracked_fact(ctx, &s(&restored, "tracked"), &est, Weight::Changed) {
                card.lead.push(f);
                card.context.est = false;
            }
        }
        "annotation.add" => {
            let note = s(&restored, "annotation");
            card.lead
                .push(Fact::changed(ctx, "card.strong", "note removed"));
            if !note.is_empty() {
                card.detail.push((Fact::detail(ctx, &note), Give::Cut));
            }
            card.context = Context::NONE;
        }
        "annotation.update" => {
            card.lead
                .push(Fact::changed(ctx, "card.strong", "previous text back"));
            card.context = Context::NONE;
        }
        "annotation.move" => {
            let back = restored.get("task").and_then(Value::as_i64).unwrap_or(0);
            let text = format!("note back on #{back}");
            card.lead.push(Fact::changed(ctx, "card.strong", &text));
            card.context = Context::NONE;
        }
        "done" | "cancel" | "accept" => {
            // The rail says which status it is back in; the line says what the
            // undo took with it (D215): the spawned next instance, the proofs.
            let status = s(&restored, "status");
            card.lead.push(Fact::changed(
                ctx,
                "card.strong",
                &format!("back to {}", san(&status)),
            ));
            if let Some(n) = restored.get("removed_spawn").and_then(Value::as_i64) {
                card.lead.push(Fact::changed(
                    ctx,
                    "warn",
                    &format!("removed the next instance #{n}"),
                ));
            }
            if let Some(n) = restored.get("checks").and_then(Value::as_i64) {
                let word = if n == 1 { "check" } else { "checks" };
                card.lead.push(Fact::changed(
                    ctx,
                    "card.strong",
                    &format!("{n} {word} reopened"),
                ));
            }
        }
        "token.correct" => {
            let back = format!("{} back", figures_of(&restored["tokens"]));
            card.lead.push(Fact::changed(ctx, "card.strong", &back));
        }
        "tag.add" => {
            let off = tag_list(&restored, "removed");
            let text = if off.is_empty() {
                "no tag had been added".to_string()
            } else {
                format!("{} taken off", plus(&off))
            };
            card.lead.push(Fact::changed(ctx, "card.strong", &text));
            card.context.tags = false;
        }
        "modify" => {
            // Every field it put back, with the value it holds again: what was
            // set is gone from the task, so the line is the only record.
            let fields = restored.get("fields").and_then(Value::as_object);
            let shown: Vec<(String, String)> = fields
                .into_iter()
                .flatten()
                .filter(|(k, _)| {
                    !matches!(k.as_str(), "active_since" | "tracked_adjustment_seconds")
                })
                .map(|(k, v)| {
                    let key = if k == "tracked_seconds" {
                        "tracked"
                    } else {
                        k.as_str()
                    };
                    let value = match v {
                        Value::Null => "cleared".to_string(),
                        Value::String(t) => san(t),
                        other if k == "tracked_seconds" => format!("{other}s"),
                        other => other.to_string(),
                    };
                    (key.to_string(), value)
                })
                .collect();
            let names: Vec<&str> = shown.iter().map(|(k, _)| k.as_str()).collect();
            card.lead.push(Fact::changed(
                ctx,
                "card.strong",
                &format!("restored {}", names.join(", ")),
            ));
            for (k, v) in &shown {
                card.detail
                    .push((Fact::detail(ctx, &format!("{k} is {v} again")), Give::Cut));
            }
        }
        _ => {
            card.lead.push(Fact::new(
                format!("restored {}", san(&restored.to_string())),
                format!("restored {}", san(&restored.to_string())),
            ));
        }
    }
    draw(ctx, card, now)
}

fn no_time(restored: &Value) -> String {
    let status = san(&s(restored, "status"));
    format!("back to {status}, no time counted")
}

/// It is cancelled and not gone (D392), so the line says how to find it.
fn say_add(ctx: &Ctx, card: &mut Card, task: &Value) {
    let what = Fact::changed(ctx, "warn", "cancelled, not deleted");
    card.lead.push(what);
    let n = &task["short_id"];
    let how = format!("`tasqx reopen {n}` brings it back, `status:cancelled` finds it");
    card.detail.push((Fact::detail(ctx, &how), Give::Cut));
}

/// The last line of `tasqx undo`: the step, which `tasqx undo --list` numbers,
/// what it looked past to get there (D391), and how it comes back (D394). A pipe
/// gets it on one line.
pub fn undone_step(ctx: &Ctx, result: &Value, redoable: bool) -> String {
    let changes = result["changes"].as_array().map_or(0, Vec::len);
    let whole = if changes > 1 {
        format!(", all {changes} changes")
    } else {
        String::new()
    };
    let mut said = format!("Step {} is undone{whole}.", result["step"]);
    let (what, them) = match result["passed_over"].as_u64() {
        None | Some(0) => (String::new(), ""),
        Some(1) => ("1 newer change that is not a step".to_string(), "it"),
        Some(n) => (format!("{n} newer changes that are not steps"), "them"),
    };
    if !what.is_empty() {
        said +=
            &format!(" It passed over {what}: a sync, an import or an older tasqx made {them}.");
    }
    if redoable {
        said += " `tasqx redo` brings it back.";
    }
    match on_terminal(ctx) {
        true => wrap_words(&said, ctx.cols).join("\n") + "\n",
        false => said + "\n",
    }
}

/// The command a person typed for `op`, or `op` itself where they are the same
/// word.
pub(super) fn verb_of(op: &str) -> &str {
    match op {
        "tag.remove" => "untag",
        "dependency.remove" => "undep",
        "annotation.add" => "annotate",
        "annotation.update" => "annotate --edit",
        "annotation.move" => "annotate --move",
        "adjust_tracked" => "adjust",
        "tag.add" => "tag",
        "token.correct" => "tokens add --correct",
        same => same,
    }
}

#[cfg(test)]
mod tests;
