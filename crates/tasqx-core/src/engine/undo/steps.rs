//! `event.steps`: the numbered steps, and which of them `undo` takes back now.

use std::collections::HashSet;

use super::newest::Newest;
use super::*;
use crate::engine::event_log::event_row;

const NOT_THE_LAST: &str =
    "something was written after it, and `undo` takes back only the last change";

impl Engine {
    /// The newest steps with their events (D390). `undo` still reverses only
    /// the newest event of the log, so at most one step can be undone.
    pub fn event_steps(&self, p: &Value) -> Result<Value, ApiError> {
        let limit = opt_u64(p, "limit")?
            .unwrap_or(20)
            .try_into()
            .unwrap_or(usize::MAX);
        // One snapshot: a step written between two of these reads would name
        // the wrong one as the last.
        let tx = self.conn.unchecked_transaction()?;
        let steps = newest_steps(&tx, limit)?;
        // A step takes its number at its first write, so the lowest number
        // wrote first.
        let oldest = steps.iter().map(|s| s.0).min().unwrap_or(i64::MAX);
        let undone = undone_events(&tx, oldest)?;
        let last = Newest::read(&tx)?;
        let mut out = Vec::with_capacity(steps.len());
        for (step, actor) in steps {
            let events = events_of(&tx, step)?;
            let mine = last.as_ref().filter(|last| last.step == Some(step));
            let refusal = mine.map(|last| last.refusal(self, &tx)).transpose()?;
            let (state, why) = state_of(&events, &undone, refusal);
            out.push(json!({
                "step": step,
                "ts": events.last().map_or(Value::Null, |e| e["ts"].clone()),
                "actor": actor,
                "state": state,
                "why": why,
                "tasks": tasks_of(&tx, &events)?,
                "events": events,
            }));
        }
        Ok(
            json!({ "count": out.len(), "last_is_a_step": last.is_some_and(|last| last.step.is_some()), "steps": out }),
        )
    }
}

/// The steps that wrote last, newest first. Not by number: a call can commit
/// twice, and another connection's step can land in between. One that only saw
/// a commit is left out, because `undo` looks past it.
fn newest_steps(tx: &Transaction, limit: usize) -> Result<Vec<(i64, String)>, ApiError> {
    let mut wrote = tx.prepare(
        "SELECT e.step, s.actor FROM events e JOIN steps s ON s.id = e.step \
         WHERE e.op NOT IN ('briefed', 'git.ref') ORDER BY e.rowid DESC",
    )?;
    let mut rows = wrote.query([])?;
    let mut steps: Vec<(i64, String)> = Vec::new();
    while steps.len() < limit {
        let Some(row) = rows.next()? else { break };
        let step: i64 = row.get(0)?;
        if !steps.iter().any(|(known, _)| *known == step) {
            steps.push((step, row.get(1)?));
        }
    }
    Ok(steps)
}

fn events_of(tx: &Transaction, step: i64) -> Result<Vec<Value>, ApiError> {
    Ok(tx
        .prepare_cached(
            "SELECT id, entity, entity_id, op, payload, ts, actor FROM events \
             WHERE step = ?1 ORDER BY rowid",
        )?
        .query_map([step], event_row)?
        .collect::<Result<_, _>>()?)
}

/// The events an `undo` took back, of the steps from `oldest` on.
fn undone_events(tx: &Transaction, oldest: i64) -> Result<HashSet<String>, ApiError> {
    let sql = "SELECT payload FROM events WHERE op = 'undo' \
               AND rowid > (SELECT MIN(rowid) FROM events WHERE step = ?1)";
    let payloads: Vec<String> = tx
        .prepare(sql)?
        .query_map([oldest], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(payloads
        .iter()
        .filter_map(|p| serde_json::from_str::<Value>(p).ok())
        .filter_map(|p| p["reverted"].as_str().map(String::from))
        .collect())
}

fn tasks_of<'a>(tx: &Transaction, events: &'a [Value]) -> Result<Vec<Value>, ApiError> {
    let mut seen = HashSet::new();
    let mut tasks = Vec::new();
    let ids = |e: &'a Value| {
        // A note that moved is off the task it left.
        let left = (e["op"] == "annotation.move").then(|| &e["payload"]["from"]);
        [Some(&e["entity_id"]), left].into_iter().flatten()
    };
    for id in events.iter().flat_map(ids).filter_map(Value::as_str) {
        if !seen.insert(id) {
            continue;
        }
        let task = tx
            .prepare_cached("SELECT short_id, title FROM tasks WHERE id = ?1")?
            .query_row([id], |r| {
                Ok(json!({ "short_id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)? }))
            })
            .optional()?;
        tasks.extend(task);
    }
    Ok(tasks)
}

/// Where a step stands, and the reason when `undo` does not take it back.
/// `refusal` is `None` for a step that is not the last, else what `undo` says.
fn state_of(
    events: &[Value],
    undone: &HashSet<String>,
    refusal: Option<Option<String>>,
) -> (&'static str, Option<String>) {
    let events: Vec<&Value> = events.iter().filter(|e| e["op"] != "git.ref").collect();
    let is_undone = |e: &&Value| e["id"].as_str().is_some_and(|id| undone.contains(id));
    let taken = &events[events.len().saturating_sub(taken_back(&events))..];
    let in_part = taken.len() < events.len();
    let only_these = || {
        let ops: Vec<_> = taken.iter().filter_map(|e| e["op"].as_str()).collect();
        let (made, taken) = (events.len(), ops.join("` and `"));
        Some(format!(
            "it made {made} changes, and `undo` takes back only `{taken}`"
        ))
    };
    if events.last().is_some_and(|e| e["op"] == "undo") {
        let why = "an undo is not undone; there is no redo";
        return ("undo", Some(why.to_string()));
    }
    match (events.iter().any(is_undone), refusal) {
        (true, _) if in_part => ("undone_in_part", only_these()),
        (true, _) => ("undone", None),
        (false, None) => ("older", Some(NOT_THE_LAST.to_string())),
        (false, Some(Some(why))) => ("refused", Some(why)),
        (false, Some(None)) if in_part => ("undoable_in_part", only_these()),
        (false, Some(None)) => ("undoable", None),
    }
}

/// How many events one `undo` reverses: the last, with the `done` before it when
/// the last is the next occurrence that `done` made (D215).
fn taken_back(events: &[&Value]) -> usize {
    if let [.., done, next] = events {
        let from = &next["payload"]["spawned_from"];
        let made = next["op"] == "add" && !from.is_null() && done["entity_id"] == *from;
        return if made && done["op"] == "done" { 2 } else { 1 };
    }
    1
}
