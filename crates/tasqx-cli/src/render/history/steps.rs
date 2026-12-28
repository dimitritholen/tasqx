//! `tasqx undo --list` (D390): the last steps, newest first.

use jiff::Timestamp;
use serde_json::Value;

use super::{change, clock_day, part_of_an_undo, who, ShortIds};
use crate::columns::{self, Column};
use crate::render::{row_cells, s, san, width, MIN_TITLE_CELLS};
use crate::theme::Ctx;

const LABELS: [&str; 6] = ["STEP", "WHEN", "WHO", "CHANGE", "TASK", "UNDO"];

/// `claude-code:3f2a` whole: its end tells two sessions of one client apart.
const WHO_CELLS: usize = 16;

/// One row per step, and under them what `tasqx undo` does now.
pub fn steps(ctx: &Ctx, result: &Value, ids: &ShortIds, limit: u64, now: Timestamp) -> String {
    let steps = list(result, "steps");
    if steps.is_empty() {
        return "No steps yet. Every change from now on gets a number here.\n".to_string();
    }
    let rows: Vec<[String; 6]> = steps.iter().map(|step| row(ctx, step, ids, now)).collect();
    let mut out = table(ctx, &rows);
    out.push('\n');
    out.push_str(&outcome(result, steps));
    if steps.len() as u64 >= limit {
        out.push_str(&format!("The newest {limit}; `--limit` shows more.\n"));
    }
    out
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

fn row(ctx: &Ctx, step: &Value, ids: &ShortIds, now: Timestamp) -> [String; 6] {
    let at = s(step, "ts");
    let when = at.parse().map_or(at, |t| clock_day(t, now));
    let maker = match s(step, "actor").as_str() {
        "user" => "you".to_string(),
        agent => who(agent),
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
        maker,
        what(ctx, step, ids, now),
        tasks(step),
        undo.into(),
    ]
}

/// What the step did: in words for one event, by name for several.
fn what(ctx: &Ctx, step: &Value, ids: &ShortIds, now: Timestamp) -> String {
    let events = list(step, "events").iter();
    let events: Vec<&Value> = events.filter(|event| !part_of_an_undo(event)).collect();
    if let [event] = events.as_slice() {
        let op = s(event, "op");
        let words = change(ctx, &op, &event["payload"], ids, now);
        // The commands' own words: with the op's name a narrow terminal cuts off
        // the number of the blocker.
        let op = match op.as_str() {
            "dependency.add" => "dep",
            "dependency.remove" => "undep",
            op => op,
        };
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
    match tasks {
        [] => String::new(),
        [task] => format!("#{} {}", task["short_id"], s(task, "title")),
        many => {
            let ids = many.iter().map(|t| format!("#{}", t["short_id"]));
            ids.collect::<Vec<_>>().join(" ")
        }
    }
}

/// The six columns in one row, or in two lines a step where they do not fit.
fn table(ctx: &Ctx, rows: &[[String; 6]]) -> String {
    let widest = |i: usize| {
        let cells = rows.iter().map(|r| width(&r[i]));
        cells.max().unwrap_or(0).max(width(LABELS[i]))
    };
    let shrinks = |i: usize, floor: usize| Column::shrinks(widest(i), widest(i).min(floor));
    let fixed = |i: usize| Column::fixed(widest(i));
    let columns = [
        fixed(0),
        fixed(1),
        shrinks(2, WHO_CELLS),
        shrinks(3, MIN_TITLE_CELLS),
        shrinks(4, MIN_TITLE_CELLS),
        fixed(5),
    ];
    let w = columns::fit(&columns, ctx.cols);
    if columns::total(&w) <= ctx.cols {
        let line = |cells: &[String; 6]| draw(ctx, &w, cells, [0, 1, 2, 3, 4, 5]);
        return header(ctx, &w, [0, 1, 2, 3, 4, 5]) + &rows.iter().map(line).collect::<String>();
    }
    let when = Column::drops(widest(1), widest(1));
    let top = columns::fit(&[fixed(0), when, shrinks(2, WHO_CELLS), fixed(5)], ctx.cols);
    let below = [fixed(0), shrinks(3, 1), shrinks(4, 1)];
    let below = columns::fit(&below, ctx.cols);
    let two = |cells: &[String; 6]| {
        let mut what = cells.clone();
        what[0].clear();
        draw(ctx, &top, cells, [0, 1, 2, 5]) + &draw(ctx, &below, &what, [0, 3, 4])
    };
    header(ctx, &top, [0, 1, 2, 5]) + &rows.iter().map(two).collect::<String>()
}

fn header<const N: usize>(ctx: &Ctx, w: &[usize], shown: [usize; N]) -> String {
    let labels = shown.map(|i| (None, LABELS[i]));
    ctx.paint("table.label", &row_cells(ctx, w, &labels)) + "\n"
}

fn draw<const N: usize>(ctx: &Ctx, w: &[usize], row: &[String; 6], shown: [usize; N]) -> String {
    let cells = shown.map(|i| {
        let style = [Some("card.strong"), Some("muted"), Some("muted")];
        (style.get(i).copied().flatten(), row[i].as_str())
    });
    row_cells(ctx, w, &cells) + "\n"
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
            "`tasqx undo` takes back part of step {}: {}.\n",
            step["step"],
            san(step["why"].as_str().unwrap_or(""))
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
