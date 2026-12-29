//! What one command changed on several tasks (D393).

use jiff::Timestamp;
use serde_json::{Map, Value};
use tasqx_core::markdown::dur_compact;

use crate::render::echo::card::{on_terminal, outcome};
use crate::render::echo::fact::{secs, sid, tag_list, Fact};
use crate::render::echo::fit::{join, pack};
use crate::render::{due_cell, field_ts, pad, s, san, truncate, width, wrap_words};
use crate::theme::Ctx;

mod question;
pub(crate) use question::question;

const INDENT: usize = 2;
const GAP: usize = 3;
/// A title cut shorter than this no longer says which task it is.
const LEAST_TITLE: usize = 16;
/// How many tasks get a line of their own.
pub(crate) const SHOWN: usize = 20;

/// The answer of `task.bulk`: what was done, and a line for each task with what
/// is its own. `before` holds the tasks as they were, for a `modify`.
pub fn several(
    ctx: &Ctx,
    result: &Value,
    changes: &[(&str, Value)],
    before: &[Value],
    now: Timestamp,
) -> String {
    let mut out = heading(ctx, result, changes, now);
    out.push_str(&listed(ctx, result, changes, (before, Told::After), now));
    let undo = Fact::role(ctx, "muted", "take it back with tasqx undo");
    out.push_str(&format!("{}\n", undo.painted));
    out
}

fn tasks_of(result: &Value) -> &[Value] {
    result["tasks"].as_array().map_or(&[], Vec::as_slice)
}

/// `1 task`, `12 tasks`.
pub fn tasks(count: usize) -> String {
    match count {
        1 => "1 task".to_string(),
        n => format!("{n} tasks"),
    }
}

/// Whether the lines are for the question or for what was done.
#[derive(Clone, Copy)]
enum Told {
    Before,
    After,
}

/// A line for each task, and the number of those that get none.
fn listed(
    ctx: &Ctx,
    result: &Value,
    changes: &[(&str, Value)],
    (before, told): (&[Value], Told),
    now: Timestamp,
) -> String {
    let tasks = tasks_of(result);
    let ids: Vec<i64> = tasks.iter().map(sid).collect();
    let mut shown: Vec<&Value> = tasks.iter().collect();
    if tasks.len() > SHOWN {
        // The core can answer in another order than the one that was read.
        shown.sort_by_key(|task| !before.iter().any(|b| sid(b) == sid(task)));
    }
    let asked = changes.iter().find(|(method, _)| *method == "task.modify");
    let asked = asked.and_then(|(_, params)| params["set"].as_object());
    let word = match told {
        Told::Before => "now",
        Told::After => "was",
    };
    let row = |task: &Value| {
        let old = before.iter().find(|b| sid(b) == sid(task));
        let old = old_values(task, old, asked, now).map(|old| format!("{word} {old}"));
        let own = [
            old.into_iter().collect(),
            consequences(task, &ids, (told, now)),
        ]
        .concat();
        let title = san(&s(task, "title"));
        [format!("#{}", sid(task)), title, own.join(", ")]
    };
    let rows: Vec<[String; 3]> = shown.into_iter().take(SHOWN).map(row).collect();
    let mut out = lines(ctx, &rows);
    if tasks.len() > SHOWN {
        let more = format!("and {} more", tasks.len() - SHOWN);
        out.push_str(&muted_line(ctx, &more));
    }
    out
}

fn muted_line(ctx: &Ctx, text: &str) -> String {
    let text = Fact::role(ctx, "muted", text).painted;
    format!("{}{text}\n", " ".repeat(INDENT))
}

fn heading(ctx: &Ctx, result: &Value, changes: &[(&str, Value)], now: Timestamp) -> String {
    let word = match changes.first().map(|(method, _)| *method) {
        Some("task.done") => "done",
        Some("task.cancel") => "cancelled",
        Some("tag.add") => "tagged",
        Some("tag.remove") => "untagged",
        _ => "modified",
    };
    let count = tasks(tasks_of(result).len());
    let mut facts = vec![outcome(ctx, word), Fact::new(count.clone(), count)];
    facts.extend(new_values(ctx, result, changes, now));
    packed(ctx, facts)
}

/// `facts` on as many lines as the screen needs.
fn packed(ctx: &Ctx, facts: Vec<Fact>) -> String {
    let packed = match on_terminal(ctx) {
        true => pack(ctx, &facts, ctx.cols, INDENT),
        false => vec![facts],
    };
    let packed: Vec<_> = packed.iter().map(|line| join(line)).collect();
    format!("{}\n", packed.join(&format!("\n{}", " ".repeat(INDENT))))
}

/// What `changes` give to all the tasks.
fn new_values(ctx: &Ctx, result: &Value, changes: &[(&str, Value)], now: Timestamp) -> Vec<Fact> {
    let mut facts = Vec::new();
    for (i, (method, params)) in changes.iter().enumerate() {
        let stored = tasks_of(result).first().map(|t| &t["results"][i]["set"]);
        for (field, value) in params["set"].as_object().into_iter().flatten() {
            // As stored where the answer has it; it does not have `tracked`.
            let value = stored.and_then(|set| set.get(field)).unwrap_or(value);
            let text = format!("{} {}", name_of(field), shown(field, value, now));
            facts.push(Fact::changed(ctx, "card.strong", &text));
        }
        let sign = if *method == "tag.remove" { "-" } else { "+" };
        let tags = tag_list(params, "tags");
        let tags: Vec<_> = tags.iter().map(|t| format!("{sign}{t}")).collect();
        let tags = tags.join(" ");
        if !tags.is_empty() {
            facts.push(Fact::changed(ctx, "tag", &tags));
        }
    }
    facts
}

/// `#3  Call the bank   was none`, the last part under the title when the
/// screen is too narrow for both.
fn lines(ctx: &Ctx, rows: &[[String; 3]]) -> String {
    let widest = |i: usize| rows.iter().map(|r| width(&r[i])).max().unwrap_or(0);
    let (id_w, own_w) = (widest(0), widest(2));
    let before = INDENT + id_w + 2;
    let room = match on_terminal(ctx) {
        true => ctx.cols.saturating_sub(before).max(LEAST_TITLE),
        false => usize::MAX,
    };
    let beside = match own_w {
        0 => room,
        w => room.saturating_sub(w + GAP),
    };
    let title_w = widest(1).min(if beside < LEAST_TITLE { room } else { beside });
    let cut = |text: &str, max: usize| truncate(text, max, ctx.caps.unicode);
    let mut out = String::new();
    for [id, title, own] in rows {
        let id = Fact::role(ctx, "card.label", &pad(id, id_w)).painted;
        let title = cut(title, title_w);
        out.push_str(&format!("{}{id}  ", " ".repeat(INDENT)));
        if own.is_empty() {
            out.push_str(&format!("{title}\n"));
        } else if beside < LEAST_TITLE {
            out.push_str(&format!("{title}\n"));
            for piece in wrap_words(own, room) {
                let own = Fact::role(ctx, "muted", &piece).painted;
                out.push_str(&format!("{}{own}\n", " ".repeat(before)));
            }
        } else {
            let own = Fact::role(ctx, "muted", own).painted;
            out.push_str(&format!(
                "{}{}{own}\n",
                pad(&title, title_w),
                " ".repeat(GAP)
            ));
        }
    }
    out
}

/// `M`, or with the names when more than one field changed. Empty when the
/// task was not read, or somebody changed it between that and this command.
fn old_values(
    task: &Value,
    was: Option<&Value>,
    asked: Option<&Map<String, Value>>,
    now: Timestamp,
) -> Option<String> {
    let (was, asked) = (was?, asked?);
    let rev = |of: &Value| of["_rev"].as_i64();
    if rev(&task["results"][0]) != rev(was).map(|r| r + 1) {
        return None;
    }
    let old = |field: &String| match field.as_str() {
        "move_due" => {
            let new = shown("due", &task["results"][0]["set"]["due"], now);
            format!("{}, to {new}", shown("due", &was["due"], now))
        }
        field => shown(field, &was[field], now),
    };
    let all: Vec<_> = match asked.len() {
        1 => asked.keys().map(old).collect(),
        _ => asked
            .keys()
            .map(|f| format!("{} {}", name_of(f), old(f)))
            .collect(),
    };
    Some(all.join(", "))
}

/// What finishing or cancelling a task moved outside this command.
fn consequences(task: &Value, ids: &[i64], (told, now): (Told, Timestamp)) -> Vec<String> {
    let mut out = Vec::new();
    for result in task["results"].as_array().into_iter().flatten() {
        if let Some(next) = result.get("spawned") {
            let due = field_ts(next, "due").map(|d| format!(", due {}", due_cell(d, now)));
            out.push(match told {
                // Its number and its date are only known once it is made.
                Told::Before => "comes back".to_string(),
                Told::After => format!("next is #{}{}", sid(next), due.unwrap_or_default()),
            });
        }
        let numbers = |key: &str| {
            let all = result[key].as_array().into_iter().flatten();
            let all = all.filter_map(|v| v.as_i64().or(v["short_id"].as_i64()));
            let others: Vec<_> = all
                .filter(|n| !ids.contains(n))
                .map(|n| format!("#{n}"))
                .collect();
            others.join(" ")
        };
        for (key, words) in [
            ("unblocked", "unblocked"),
            ("blocked_by", "still waited on"),
        ] {
            let others = numbers(key);
            if !others.is_empty() {
                out.push(format!("{words} {others}"));
            }
        }
    }
    out
}

fn name_of(field: &str) -> &str {
    match field {
        "recurrence" => "repeat",
        "budget_tokens" => "budget",
        "move_due" => "due moved",
        other => other,
    }
}

fn shown(field: &str, value: &Value, now: Timestamp) -> String {
    match (field, value) {
        (_, Value::Null) => "none".to_string(),
        ("due" | "scheduled" | "wait", Value::String(ts)) => match ts.parse() {
            Ok(at) => due_cell(at, now),
            Err(_) => san(ts),
        },
        ("tracked", Value::String(d)) if secs(d) == 0 => "none".to_string(),
        ("estimate" | "tracked", Value::String(d)) => dur_compact(secs(d)),
        (_, Value::String(text)) => san(text),
        (_, other) => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
