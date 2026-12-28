//! `tasqx undo --list` (D390): the last steps, newest first.

use jiff::Timestamp;
use serde_json::Value;

use super::{change, clock_day, part_of_an_undo, ShortIds};
use crate::columns::{self, Column};
use crate::render::{row_cells, s, san, width, MIN_TITLE_CELLS};
use crate::theme::Ctx;

const LABELS: [&str; 6] = ["STEP", "WHEN", "WHO", "CHANGE", "TASK", "UNDO"];

/// One row per step, and under them what `tasqx undo` does now.
pub fn steps(ctx: &Ctx, result: &Value, limit: u64, now: Timestamp) -> String {
    let steps = list(result, "steps");
    if steps.is_empty() {
        return "No steps yet. Every change from now on gets a number here.\n".to_string();
    }
    let rows: Vec<[String; 6]> = steps.iter().map(|step| row(ctx, step, now)).collect();
    let mut out = table(ctx, &rows);
    out.push('\n');
    out.push_str(&outcome(result, &steps));
    if steps.len() as u64 >= limit {
        out.push_str(&format!("The newest {limit}; `--limit` shows more.\n"));
    }
    out
}

fn list(v: &Value, key: &str) -> Vec<Value> {
    v[key].as_array().cloned().unwrap_or_default()
}

fn row(ctx: &Ctx, step: &Value, now: Timestamp) -> [String; 6] {
    let at = s(step, "ts");
    let when = at.parse().map_or(at, |t| clock_day(t, now));
    let who = match s(step, "actor").as_str() {
        "user" => "you".to_string(),
        agent => agent.to_string(),
    };
    let undo = match step["state"].as_str() {
        Some("undoable") => "yes",
        Some("undoable_in_part") => "in part",
        Some("undone") => "undone",
        Some("undone_in_part") => "partly undone",
        Some("refused") => "no",
        // An older step or an undo: the line under the table says what is next.
        _ => "",
    };
    let number = step["step"].to_string();
    [
        number,
        when,
        who,
        what(ctx, step, now),
        tasks(step),
        undo.into(),
    ]
}

/// What the step did: in words for one event, by name for several.
fn what(ctx: &Ctx, step: &Value, now: Timestamp) -> String {
    let mut events = list(step, "events");
    events.retain(|event| !part_of_an_undo(event));
    if let [event] = events.as_slice() {
        let op = s(event, "op");
        let words = change(ctx, &op, &event["payload"], &ShortIds::new(), now);
        return format!("{op} {words}").trim_end().to_string();
    }
    let mut ops: Vec<(String, usize)> = Vec::new();
    for op in events.iter().map(|e| s(e, "op")) {
        match ops.iter_mut().find(|(known, _)| *known == op) {
            Some((_, n)) => *n += 1,
            None => ops.push((op, 1)),
        }
    }
    let name = |(op, n): (String, usize)| if n == 1 { op } else { format!("{op} x{n}") };
    ops.into_iter().map(name).collect::<Vec<_>>().join(", ")
}

fn tasks(step: &Value) -> String {
    let tasks = list(step, "tasks");
    match tasks.as_slice() {
        [] => String::new(),
        [task] => format!("#{} {}", task["short_id"], s(task, "title")),
        many => {
            let ids = many.iter().map(|t| format!("#{}", t["short_id"]));
            ids.collect::<Vec<_>>().join(" ")
        }
    }
}

fn table(ctx: &Ctx, rows: &[[String; 6]]) -> String {
    let widest = |i: usize| {
        let cells = rows.iter().map(|r| width(&r[i]));
        cells.max().unwrap_or(0).max(width(LABELS[i]))
    };
    let shrinks = |i: usize| Column::shrinks(widest(i), widest(i).min(MIN_TITLE_CELLS));
    let w = columns::fit(
        &[
            Column::fixed(widest(0)),
            Column::fixed(widest(1)),
            Column::drops(widest(2), 8),
            shrinks(3),
            shrinks(4),
            Column::fixed(widest(5)),
        ],
        ctx.cols,
    );
    let mut out = ctx.paint(
        "table.label",
        &row_cells(ctx, &w, &LABELS.map(|l| (None, l))),
    );
    out.push('\n');
    let styles = [
        Some("card.strong"),
        Some("muted"),
        Some("muted"),
        None,
        None,
        None,
    ];
    for r in rows {
        let cells: [_; 6] = std::array::from_fn(|i| (styles[i], r[i].as_str()));
        out.push_str(&row_cells(ctx, &w, &cells));
        out.push('\n');
    }
    out
}

/// Only the newest change of the store can be undone, so one line says it all.
fn outcome(result: &Value, steps: &[Value]) -> String {
    if result["last_is_a_step"] == false {
        return "The last change has no step number: a sync, an import or an older tasqx made \
                it. `tasqx undo` starts there.\n"
            .to_string();
    }
    let by_state = |state: &str| steps.iter().find(|step| step["state"] == state);
    if let Some(step) = by_state("undoable") {
        return format!("`tasqx undo` takes back step {}.\n", step["step"]);
    }
    if let Some(step) = by_state("undoable_in_part") {
        return format!(
            "`tasqx undo` takes back only the last change of step {}.\n",
            step["step"]
        );
    }
    match by_state("refused") {
        Some(step) => format!(
            "`tasqx undo` cannot take back step {}: {}\n",
            step["step"],
            san(step["why"].as_str().unwrap_or(""))
        ),
        None => "The last change is an undo, and there is no redo.\n".to_string(),
    }
}
