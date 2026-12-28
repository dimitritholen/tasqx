//! `event.steps`: the numbered steps, and which of them `undo` takes back now.

use std::collections::HashSet;

use super::log::{first_step, newest_own, Log, Stands};
use super::redo::{next_redo, Next, Plan};
use super::*;
use crate::engine::event_log::event_row;

impl Engine {
    /// The newest steps with their events (D390), each with what
    /// `event.revert {step}` does with it now (D391).
    pub fn event_steps(&self, p: &Value) -> Result<Value, ApiError> {
        let limit = opt_u64(p, "limit")?
            .unwrap_or(20)
            .try_into()
            .unwrap_or(usize::MAX);
        let Some(first) = first_step(&self.conn)? else {
            return Ok(json!({ "count": 0, "next": null, "redo": null, "steps": [] }));
        };
        // The write lock, for the undo that `refusal` runs. It also makes this
        // one snapshot. Never committed.
        let tx = self.begin_mutation()?;
        let steps = newest_steps(&tx, first, limit)?;
        // A step takes its number at its first write, so the lowest number
        // wrote first.
        let oldest = steps.iter().map(|s| s.0).min();
        let log = oldest.map(|oldest| Log::since(&tx, oldest)).transpose()?;
        let mut out = Vec::with_capacity(steps.len());
        for (log, (step, actor)) in log.iter().cycle().zip(steps) {
            let events = events_of(&tx, step)?;
            let (state, why) = match log.stands(step) {
                Stands::Undone => ("undone", None),
                Stands::IsAnUndo => ("undo", None),
                Stands::Yes => match self.refusal(&tx, log, step)? {
                    None => ("undoable", None),
                    why => ("refused", why),
                },
            };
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
        let next = newest_own(&tx, &storage::caller(), None)?;
        // The same look as the list; what lands after it is found at the write.
        let redo = next_redo(&tx)?.ok();
        let plan = redo.map(|next| (self.plan(&tx, &next), next));
        tx.rollback()?;
        let redo = plan.and_then(|(plan, next)| self.mark_redoable(&mut out, plan, &next));
        Ok(json!({ "count": out.len(), "next": next, "redo": redo, "steps": out }))
    }

    /// Say at the undo that `event.redo` takes next whether it goes, and answer
    /// which step that brings back. It runs the redo and keeps nothing.
    fn mark_redoable(
        &self,
        steps: &mut [Value],
        plan: Result<Plan, ApiError>,
        next: &Next,
    ) -> Option<i64> {
        let ran = plan.and_then(|plan| self.redo(next, &plan, true));
        let refused = ran.err().map(|e| e.message);
        if let Some(row) = steps.iter_mut().find(|row| row["step"] == next.undo) {
            row["why"] = json!(refused);
            if refused.is_none() {
                row["state"] = json!("redoable");
            }
        }
        refused.is_none().then_some(next.step)
    }
}

/// `CROSS JOIN` keeps SQLite on the log, from its end; it may not start from
/// `steps` and sort.
const WROTE_LAST: &str = "SELECT e.step, s.actor FROM events e CROSS JOIN steps s \
     ON s.id = e.step WHERE e.op NOT IN ('briefed', 'git.ref') AND e.rowid >= ?1 \
     ORDER BY e.rowid DESC";

/// The steps that wrote last, newest first. Not by number: a call can commit
/// twice, and another connection's step can land in between. One that only saw
/// a commit is left out, because `undo` looks past it.
fn newest_steps(
    tx: &Transaction,
    first: i64,
    limit: usize,
) -> Result<Vec<(i64, String)>, ApiError> {
    let mut wrote = tx.prepare(WROTE_LAST)?;
    let mut rows = wrote.query([first])?;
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

pub(super) fn events_of(tx: &Transaction, step: i64) -> Result<Vec<Value>, ApiError> {
    Ok(tx
        .prepare_cached(
            "SELECT id, entity, entity_id, op, payload, ts, actor FROM events \
             WHERE step = ?1 ORDER BY rowid",
        )?
        .query_map([step], event_row)?
        .collect::<Result<_, _>>()?)
}

pub(super) fn tasks_of<'a>(tx: &Transaction, events: &'a [Value]) -> Result<Vec<Value>, ApiError> {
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
            .prepare_cached("SELECT id, short_id, title FROM tasks WHERE id = ?1")?
            .query_row([id], |r| {
                let (id, short_id): (String, i64) = (r.get(0)?, r.get(1)?);
                Ok(json!({ "id": id, "short_id": short_id, "title": r.get::<_, String>(2)? }))
            })
            .optional()?;
        tasks.extend(task);
    }
    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::StatementStatus;

    /// A store that is older than the steps has a long log without numbers, and
    /// the list must not read through it.
    #[test]
    fn the_log_from_before_the_steps_is_not_read() {
        let e = Engine::open_in_memory().unwrap();
        for _ in 0..500 {
            e.task_add(&json!({ "title": "t" })).unwrap();
        }
        e.conn.execute("UPDATE events SET step = NULL", []).unwrap();
        assert_eq!(first_step(&e.conn).unwrap(), None);
        let _step = crate::storage::one_step("task.add");
        e.task_add(&json!({ "title": "t" })).unwrap();

        let first = first_step(&e.conn).unwrap().unwrap();
        let mut wrote = e.conn.prepare(WROTE_LAST).unwrap();
        let rows = wrote.query_map([first], |_| Ok(())).unwrap().count();
        assert_eq!(rows, 1);
        let work = wrote.get_status(StatementStatus::VmStep);
        assert!(work < 100, "{work} steps of SQLite for one event");
    }
}
