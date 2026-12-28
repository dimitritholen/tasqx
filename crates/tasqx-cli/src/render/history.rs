//! `tasqx history <ref>` (D262): one task's events, newest first.

use crate::render::reports::token_counts::count_event;
use crate::render::{
    calendar_date, day_ago, due_cell, note_first_line, row_cells, s, san, width, MIN_TITLE_CELLS,
};
use std::collections::HashMap;

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::datetime::local_day::{clock::time_text, local_date};
use tasqx_core::markdown::TimeFormat;

use crate::columns::{self, Column};
use crate::theme::Ctx;
use tasqx_core::markdown::dur_compact;

/// The short ids of the tasks a dependency event names, by uuid: the payload
/// carries the uuid, and the reader knows the task by its number.
pub type ShortIds = HashMap<String, i64>;

/// `tasqx history <ref>`: the task by name, then one row per event of
/// `event.list {ref}`, newest first by the event's own `ts`. The page is the
/// one `event.list` chose by id; it is shown by time, so an imported or synced
/// event sits where it happened, and events of one instant keep the order
/// `event.list` gave them. ACTOR is drawn
/// only when some row has one. When the page is full, a footer says that older
/// events may exist and how to see them, because `event.list` has no total.
pub fn history(
    ctx: &Ctx,
    task: &Value,
    result: &Value,
    ids: &ShortIds,
    limit: u64,
    now: Timestamp,
) -> String {
    let sid = task.get("short_id").and_then(Value::as_i64).unwrap_or(0);
    let mut out = format!(
        "{}  {}\n\n",
        ctx.paint("card.label", &format!("#{sid}")),
        ctx.paint("card.strong", &s(task, "title"))
    );
    let empty = Vec::new();
    let page = result
        .get("events")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let mut events: Vec<&Value> = page.iter().filter(|e| !part_of_an_undo(e)).collect();
    events.sort_by_key(|e| {
        std::cmp::Reverse(
            e.get("ts")
                .and_then(Value::as_str)
                .and_then(|t| t.parse::<Timestamp>().ok()),
        )
    });
    let rows: Vec<[String; 4]> = events
        .iter()
        .map(|e| {
            let at = s(e, "ts");
            let when = match at.parse::<Timestamp>() {
                Ok(t) if ctx.time_format != TimeFormat::Iso => clock_day(t, now),
                _ => at,
            };
            let op = s(e, "op");
            let payload = e.get("payload").unwrap_or(&Value::Null);
            let what = change(ctx, &op, payload, ids, now);
            [when, op, what, s(e, "actor")]
        })
        .collect();
    let widest = |i: usize, label: &str| {
        let content = rows.iter().map(|r| width(&r[i])).max().unwrap_or(0);
        if content == 0 && i == 3 {
            0
        } else {
            content.max(width(label))
        }
    };
    let change_w = widest(2, "CHANGE");
    let w = columns::fit(
        &[
            Column::fixed(widest(0, "WHEN")),
            Column::fixed(widest(1, "OP")),
            Column::shrinks(change_w, change_w.min(MIN_TITLE_CELLS)),
            Column::drops(widest(3, "ACTOR"), 8),
        ],
        ctx.cols,
    );
    out.push_str(&ctx.paint(
        "table.label",
        &row_cells(
            ctx,
            &w,
            &[
                (None, "WHEN"),
                (None, "OP"),
                (None, "CHANGE"),
                (None, "ACTOR"),
            ],
        ),
    ));
    out.push('\n');
    for r in &rows {
        out.push_str(&row_cells(
            ctx,
            &w,
            &[
                (Some("muted"), r[0].as_str()),
                (Some("card.strong"), r[1].as_str()),
                (None, r[2].as_str()),
                (Some("muted"), r[3].as_str()),
            ],
        ));
        out.push('\n');
    }
    if page.len() as u64 >= limit {
        out.push_str(&ctx.paint(
            "muted",
            &format!("\nthe newest {limit}; `--limit` shows more\n"),
        ));
    }
    out
}

/// An event the `undo` beside it wrote as well (D389): one thing the user did,
/// so one row.
fn part_of_an_undo(event: &Value) -> bool {
    event["op"] == "annotation.remove" && event["payload"]["undoes"].is_string()
}

/// `today 16:19`, `yesterday 09:02`, `12 Dec 16:19`: the day [`day_ago`] would
/// name, and the time, because two events of one day are told apart by it. Both
/// are on the clock here (D382).
fn clock_day(at: Timestamp, now: Timestamp) -> String {
    let day = match day_ago(at, now).as_str() {
        d @ ("today" | "yesterday") => d.to_string(),
        _ => calendar_date(local_date(at), local_date(now)),
    };
    format!("{day} {}", time_text(at))
}

/// What an event changed, in words, from its payload. The ops a reader meets
/// on every task have their own spelling; any other op lists its plain fields,
/// so an op this build has no words for still says something.
fn change(ctx: &Ctx, op: &str, p: &Value, ids: &ShortIds, now: Timestamp) -> String {
    let tags = |key: &str, sign: &str| {
        p.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|t| format!("{sign}{}", san(t)))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    };
    match op {
        "add" => s(p, "title"),
        "tag.add" => tags("added", "+"),
        "tag.remove" => tags("tags", "-"),
        "dependency.add" | "dependency.remove" => p
            .get("depends_on")
            .and_then(Value::as_str)
            .and_then(|u| ids.get(u))
            .map_or_else(String::new, |n| format!("on #{n}")),
        "annotation.add" | "annotation.update" => san(note_first_line(
            p.get("body").and_then(Value::as_str).unwrap_or(""),
        )),
        "stop" => format!("tracked {}", dur_compact(iso_secs(&s(p, "tracked")))),
        "adjust_tracked" => {
            let d = p.get("delta_seconds").and_then(Value::as_i64).unwrap_or(0);
            let sign = if d < 0 { "-" } else { "+" };
            format!("{sign}{} {}", dur_compact(d.abs()), s(p, "reason"))
                .trim_end()
                .to_string()
        }
        "token.add" | "token.correct" | "token.remove" => count_event(p, arrow(ctx)),
        "undo" => format!("reverted {}", s(p, "reverted_op")),
        "modify" => fields(ctx, p, Some(now)),
        _ => fields(ctx, p, None),
    }
}

/// From an old value to the new one, in what the terminal can draw.
fn arrow(ctx: &Ctx) -> &'static str {
    if ctx.caps.unicode {
        "→"
    } else {
        "->"
    }
}

/// An op without its own spelling: `from -> to` when it moved a status, else
/// each plain field as `key value`, `key` alone for a flag that is set. Ids,
/// lists and objects are left out, and so is `before`, the old values a
/// `modify` keeps for undo. `now` is given for `modify` alone, whose values are
/// the ones it set: an instant reads as its day (`due`) and a null as
/// `cleared`. Anywhere else an instant only stamps the event the WHEN column
/// already dates, and a null is a field the op left unset.
fn fields(ctx: &Ctx, p: &Value, now: Option<Timestamp>) -> String {
    let Some(map) = p.as_object() else {
        return String::new();
    };
    let plain = |k: &str| map.get(k).and_then(|v| value(v, now));
    if let (Some(from), Some(to)) = (plain("from"), plain("to")) {
        return format!("{from} {} {to}", arrow(ctx));
    }
    map.iter()
        .filter(|(k, _)| k.as_str() != "before")
        .filter_map(|(k, v)| match v {
            Value::Bool(true) => Some(san(k)),
            Value::Bool(false) => None,
            _ => value(v, now).map(|v| format!("{} {v}", san(k))),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// One payload value as a reader would say it, or `None` for one that means
/// nothing on its own: a uuid, a list, an object, or an instant or a null
/// when there is no `now` (see [`fields`]).
fn value(v: &Value, now: Option<Timestamp>) -> Option<String> {
    match v {
        Value::Null => now.map(|_| "cleared".to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(t) if is_uuid(t) => None,
        Value::String(t) => match t.parse::<Timestamp>() {
            Ok(at) => now.map(|now| due_cell(at, now)),
            Err(_) => {
                Some(tasqx_core::datetime::duration_secs(t).map_or_else(|| san(t), dur_compact))
            }
        },
        _ => None,
    }
}

/// The 8-4-4-4-12 hex shape every id in the store has.
fn is_uuid(t: &str) -> bool {
    t.len() == 36
        && t.char_indices().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

fn iso_secs(iso: &str) -> i64 {
    tasqx_core::datetime::duration_secs(iso).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tasqx_core::Engine;

    /// D389: an undone note is one row, and a full page still says that older
    /// events may exist, although a row of it is left out.
    #[test]
    fn an_undone_note_is_one_row_and_a_full_page_keeps_its_footer() {
        let mono = crate::theme::builtin("mono").unwrap();
        let caps = crate::theme::Caps {
            depth: crate::theme::ColorDepth::Truecolor,
            ansi: false,
            unicode: true,
        };
        let ctx = Ctx::new(mono, caps).with_time_format(TimeFormat::Iso);
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "t" })).unwrap();
        e.annotation_add(&json!({ "ref": 1, "body": "wrong" }))
            .unwrap();
        e.event_revert_with(&json!({})).unwrap();

        let shown = |limit: u64| {
            let task = e.task_get(&json!({ "ref": 1 })).unwrap();
            let mut page = e
                .event_list(&json!({ "ref": task["id"], "limit": limit }))
                .unwrap();
            for event in page["events"].as_array_mut().unwrap() {
                event["ts"] = json!("2026-01-02T03:04:05Z");
                event["actor"] = Value::Null;
            }
            let now = crate::clock::now();
            history(&ctx, &task, &page, &ShortIds::new(), limit, now)
        };
        let newest = "#1  t\n\n\
            WHEN                  OP              CHANGE\n\
            2026-01-02T03:04:05Z  undo            reverted annotation.add\n\
            2026-01-02T03:04:05Z  annotation.add\n";
        let first = "2026-01-02T03:04:05Z  add             t\n";
        assert_eq!(shown(50), format!("{newest}{first}"));
        let footer = "\nthe newest 3; `--limit` shows more\n";
        assert_eq!(shown(3), format!("{newest}{footer}"));
    }
}
