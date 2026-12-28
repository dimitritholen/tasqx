//! `event.steps`: the numbered steps, and which of them `undo` takes back now.

use std::collections::HashSet;

use super::*;
use crate::engine::event_log::event_row;

const NOT_THE_LAST: &str =
    "something was written after it, and `undo` takes back only the last change";

const ONLY_THE_LAST: &str =
    "it made more than one change, and `undo` takes back only the last of them";

impl Engine {
    /// The newest steps with their events (D390). `undo` still reverses only
    /// the newest event of the log, so at most one step can be undone.
    pub fn event_steps(&self, p: &Value) -> Result<Value, ApiError> {
        let limit = opt_u64(p, "limit")?.unwrap_or(20).min(i64::MAX as u64) as i64;
        // One snapshot: a step written between two of these reads would name
        // the wrong one as the last.
        let tx = self.conn.unchecked_transaction()?;
        let steps: Vec<(i64, String)> = tx
            .prepare("SELECT id, actor FROM steps ORDER BY id DESC LIMIT ?1")?
            .query_map([limit], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let undone = undone_events(&tx, steps.last().map_or(i64::MAX, |s| s.0))?;
        let last = last_event(&tx)?;
        let mut last_is_listed = false;
        let mut out = Vec::with_capacity(steps.len());
        for (step, actor) in steps {
            let events = events_of(&tx, step)?;
            let has_last = events.iter().any(|e| e["id"].as_str() == last.as_deref());
            last_is_listed |= has_last;
            let (state, why) = state_of(&tx, &events, &undone, has_last);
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
        Ok(json!({ "count": out.len(), "last_is_a_step": last_is_listed, "steps": out }))
    }
}

/// The event `event.revert` starts from.
fn last_event(tx: &Transaction) -> Result<Option<String>, ApiError> {
    Ok(tx
        .query_row(
            "SELECT id FROM events WHERE op NOT IN ('briefed', 'git.ref') \
             ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?)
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

fn tasks_of(tx: &Transaction, events: &[Value]) -> Result<Vec<Value>, ApiError> {
    let mut seen = HashSet::new();
    let mut tasks = Vec::new();
    for id in events.iter().filter_map(|e| e["entity_id"].as_str()) {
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
fn state_of(
    tx: &Transaction,
    events: &[Value],
    undone: &HashSet<String>,
    has_last: bool,
) -> (&'static str, Option<String>) {
    let is_undone = |e: &Value| e["id"].as_str().is_some_and(|id| undone.contains(id));
    let taken = taken_back(events);
    let Some(newest) = taken.first() else {
        return ("older", Some(NOT_THE_LAST.to_string()));
    };
    let in_part = taken.len() < events.len();
    let op = newest["op"].as_str().unwrap_or("");
    if op == "undo" {
        return (
            "undo",
            Some("an undo is not undone; there is no redo".into()),
        );
    }
    if events.iter().any(is_undone) {
        return if in_part {
            ("undone_in_part", Some(ONLY_THE_LAST.to_string()))
        } else {
            ("undone", None)
        };
    }
    if !has_last {
        return ("older", Some(NOT_THE_LAST.to_string()));
    }
    if op == "done" && !newest["payload"]["tokens"].is_null() {
        let why = "it also recorded tokens, and `undo` does not take those back";
        return ("refused", Some(why.to_string()));
    }
    if UNDOABLE_OPS.contains(&op) {
        return if in_part {
            ("undoable_in_part", Some(ONLY_THE_LAST.to_string()))
        } else {
            ("undoable", None)
        };
    }
    ("refused", Some(why_refused(tx, newest)))
}

/// The reason `event.revert` gives, with its way back filled in.
fn why_refused(tx: &Transaction, newest: &Value) -> String {
    let why = NOT_UNDOABLE
        .iter()
        .find(|(known, _)| newest["op"] == *known);
    let why = why.map_or("this build does not know how to reverse it", |(_, why)| why);
    let entity = newest["entity_id"].as_str().unwrap_or("");
    way_back::fill(tx, entity, &newest["payload"], why)
}

/// The events one `undo` reverses: the last, with the `done` before it when the
/// last is the next occurrence that `done` made (D215).
fn taken_back(events: &[Value]) -> &[Value] {
    if let [.., done, next] = events {
        let from = &next["payload"]["spawned_from"];
        let made = next["op"] == "add" && !from.is_null() && done["entity_id"] == *from;
        if made && done["op"] == "done" {
            return &events[events.len() - 2..];
        }
    }
    &events[events.len().saturating_sub(1)..]
}
