//! What one command changed on several tasks (D393).

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::card::{on_terminal, outcome};
use crate::render::echo::fact::{sid, tag_list, Fact};
use crate::render::echo::fit::{join, pack};
use crate::render::{due_cell, field_ts, pad, s, san, truncate, width, wrap_words};
use crate::theme::Ctx;

const INDENT: usize = 2;
const GAP: usize = 3;
/// A title cut shorter than this no longer says which task it is.
const LEAST_TITLE: usize = 16;
/// How many tasks get a line of their own.
pub(crate) const SHOWN: usize = 20;

/// The answer of `task.bulk`: what was done, and a line for each task with what
/// is its own.
pub fn several(ctx: &Ctx, result: &Value, changes: &[(&str, Value)], now: Timestamp) -> String {
    let none = Vec::new();
    let tasks = result["tasks"].as_array().unwrap_or(&none);
    let ids: Vec<i64> = tasks.iter().map(sid).collect();
    let rows: Vec<[String; 3]> = tasks
        .iter()
        .take(SHOWN)
        .map(|task| {
            let own = consequences(task, &ids, now);
            [
                format!("#{}", sid(task)),
                san(&s(task, "title")),
                own.join(", "),
            ]
        })
        .collect();
    let mut out = heading(ctx, tasks, changes);
    out.push_str(&lines(ctx, &rows));
    if tasks.len() > SHOWN {
        let more = format!("and {} more", tasks.len() - SHOWN);
        let more = Fact::role(ctx, "muted", &more).painted;
        out.push_str(&format!("{}{more}\n", " ".repeat(INDENT)));
    }
    let undo = Fact::role(ctx, "muted", "take it back with tasqx undo");
    out.push_str(&format!("{}\n", undo.painted));
    out
}

fn heading(ctx: &Ctx, tasks: &[Value], changes: &[(&str, Value)]) -> String {
    let word = match changes.first().map(|(method, _)| *method) {
        Some("task.done") => "done",
        Some("task.cancel") => "cancelled",
        Some("tag.add") => "tagged",
        Some("tag.remove") => "untagged",
        _ => "changed",
    };
    let count = match tasks.len() {
        1 => "1 task".to_string(),
        n => format!("{n} tasks"),
    };
    let mut facts = vec![outcome(ctx, word), Fact::new(count.clone(), count)];
    for (method, params) in changes {
        let sign = if *method == "tag.remove" { "-" } else { "+" };
        let tags = tag_list(params, "tags");
        let tags: Vec<_> = tags.iter().map(|t| format!("{sign}{t}")).collect();
        let tags = tags.join(" ");
        if !tags.is_empty() {
            facts.push(Fact::changed(ctx, "tag", &tags));
        }
    }
    let packed = match on_terminal(ctx) {
        true => pack(ctx, &facts, ctx.cols, INDENT),
        false => vec![facts],
    };
    let packed: Vec<_> = packed.iter().map(|line| join(line)).collect();
    format!("{}\n", packed.join(&format!("\n{}", " ".repeat(INDENT))))
}

/// `#3  Call the bank   next is #9`, the last part under the title when the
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

/// What finishing or cancelling a task moved outside this command.
fn consequences(task: &Value, ids: &[i64], now: Timestamp) -> Vec<String> {
    let mut out = Vec::new();
    for result in task["results"].as_array().into_iter().flatten() {
        if let Some(next) = result.get("spawned") {
            let due = field_ts(next, "due").map(|d| format!(", due {}", due_cell(d, now)));
            out.push(format!("next is #{}{}", sid(next), due.unwrap_or_default()));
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

#[cfg(test)]
mod tests;
