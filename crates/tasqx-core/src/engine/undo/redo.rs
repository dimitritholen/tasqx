//! `event.redo`: the step that the last `undo` took back, done again (D394).

use std::collections::HashSet;

use super::again::{call, Again};
use super::change::Change;
use super::log::{first_step, Log, Undone, CHANGES};
use super::refusals::{later_change, naming};
use super::steps::{events_of, tasks_of};
use super::*;
use crate::storage::Redo;

/// The undo that `redo` takes next.
pub(super) struct Next {
    pub(super) undo: i64,
    /// The step it took back.
    pub(super) step: i64,
}

impl Engine {
    /// `event.redo` — do again what the caller's newest `undo` took back, unless
    /// they did something new since. It is one call of the operation that made
    /// the step, so it happens now, as a new step that `undo` takes back again.
    pub fn event_redo(&self) -> Result<Value, ApiError> {
        let next = self.next_redo()??;
        let op = self.redo(&next, false)?;
        let tx = self.conn.unchecked_transaction()?;
        let newest = "SELECT MAX(id) FROM steps WHERE redoes = ?1";
        let step: i64 = tx.query_row(newest, [next.step], |r| r.get(0))?;
        let events = events_of(&tx, step)?;
        Ok(json!({
            "step": step,
            "redone": next.step,
            "undo": next.undo,
            "op": op,
            "tasks": tasks_of(&tx, &events)?,
            "events": events,
        }))
    }

    /// The undo that a `redo` of the caller would take, or why there is none.
    pub(super) fn next_redo(&self) -> Result<Result<Next, ApiError>, ApiError> {
        newest_undo(&self.conn, &storage::caller())
    }

    /// Run the step again and answer its operation; `rehearse` keeps nothing of
    /// it. The first write checks that the log still ends where it did here.
    pub(super) fn redo(&self, next: &Next, rehearse: bool) -> Result<String, ApiError> {
        let (change, again, seen) = self.look(next)?;
        let redo = Redo {
            step: next.step,
            seen,
            rehearse,
        };
        let done = storage::redoing(redo, || (again.run)(self, &again.params));
        done.map_err(|e| self.on_the_task(&change, next.step, e))?;
        Ok(change.op)
    }

    /// What the step was, and whether somebody else changed the same since the
    /// undo. The caller's own later steps are redos of what was undone before.
    fn look(&self, next: &Next) -> Result<(Change, Again, i64), ApiError> {
        let tx = self.conn.unchecked_transaction()?;
        let seen = storage::end_of_log(&tx)?;
        let log = Log::since(&tx, next.step)?;
        let changes = log.of(next.step);
        let caller = storage::caller();
        for change in &changes {
            if let Some(later) = log.changed_since(next.undo, change, &caller) {
                return Err(later_change(&tx, change, next.step, later));
            }
        }
        let first = changes.first().cloned();
        let first = first.ok_or_else(|| ApiError::conflict("this step wrote nothing."))?;
        let again = call(&tx, &changes).map_err(|e| self.on_the_task(&first, next.step, e))?;
        Ok((first, again, seen))
    }

    fn on_the_task(&self, change: &Change, step: i64, e: ApiError) -> ApiError {
        let Ok(task) = self.task_by_id_on(&self.conn, &change.entity_id) else {
            return e;
        };
        let why = e.message.replace("<ref>", &task.short_id.to_string());
        let why = naming(&task, why);
        ApiError {
            message: format!("step {step} (`{}`) cannot be redone: {why}", change.op),
            ..e
        }
    }
}

/// From the end of the log back, over what `caller` did: a redo uses up the undo
/// of the step it did again, and the first undo that is left is the next one. A
/// change that is neither ends the walk.
fn newest_undo(conn: &Connection, caller: &str) -> Result<Result<Next, ApiError>, ApiError> {
    let none = |why: String| ApiError::not_found(format!("there is nothing to redo: {why}"), None);
    let Some(first) = first_step(conn)? else {
        return Ok(Err(none("you have undone nothing".to_string())));
    };
    let (mut undone, mut redone) = (Undone::default(), HashSet::new());
    for change in conn
        .prepare(CHANGES)?
        .query_map([first], Change::from_row)?
    {
        let change = change?;
        undone.see(&change);
        let Some(step) = change
            .step
            .filter(|_| change.actor.as_deref() == Some(caller))
        else {
            continue;
        };
        if change.redoes.is_some() {
            redone.extend(change.redoes);
        } else if undone.undos.contains(&step) {
            if let Some(took_back) = change.undid.filter(|step| !redone.contains(step)) {
                return Ok(Ok(Next {
                    undo: step,
                    step: took_back,
                }));
            }
        } else if redone.is_empty() {
            let why = format!("step {step} is your newest change, and it is no undo");
            return Ok(Err(none(why)));
        } else {
            return Ok(Err(none("every undo of yours is redone".to_string())));
        }
    }
    Ok(Err(none("you have undone nothing".to_string())))
}
