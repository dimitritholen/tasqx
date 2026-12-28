//! `event.redo`: the step that the last `undo` took back, done again (D394).

use std::collections::HashSet;

use super::again::{call, Again};
use super::change::Change;
use super::log::{first_step, Log, Undone, CHANGES};
use super::refusals::{later_change, naming};
use super::same::require_same;
use super::steps::{events_of, tasks_of};
use super::*;
use crate::storage::Redo;

/// The undo that `redo` takes next.
pub(super) struct Next {
    pub(super) undo: i64,
    /// The step it took back.
    pub(super) step: i64,
}

/// How to do a step again, decided in one look at the store.
pub(super) struct Plan {
    /// The change that speaks for the step.
    change: Change,
    again: Again,
    /// The end of the log at the look.
    seen: i64,
}

impl Engine {
    /// `event.redo` — do again what the caller's newest `undo` took back, unless
    /// they did something new since. It is one call of the operation that made
    /// the step, so it happens now, as a new step that `undo` takes back again.
    pub fn event_redo(&self) -> Result<Value, ApiError> {
        let tx = self.conn.unchecked_transaction()?;
        let next = next_redo(&tx)??;
        let plan = self.plan(&tx, &next)?;
        drop(tx);
        let mut wrote = self.redo(&next, &plan, false)?;
        Ok(json!({
            "step": wrote["step"],
            "redone": next.step,
            "undo": next.undo,
            "op": plan.change.op,
            "tasks": wrote["tasks"].take(),
            "events": wrote["events"].take(),
        }))
    }

    /// Run the step again and answer what it wrote; `rehearse` keeps nothing of
    /// it. The first write checks that the log still ends where the plan saw it.
    pub(super) fn redo(&self, next: &Next, plan: &Plan, rehearse: bool) -> Result<Value, ApiError> {
        let redo = Redo {
            step: next.step,
            seen: plan.seen,
            rehearse,
            wrote: None,
        };
        let run = || (plan.again.run)(self, &plan.again.params);
        let wrote = storage::redoing(redo, run).and_then(|wrote| wrote.ok_or_else(changes_nothing));
        wrote.map_err(|e| self.on_the_task(&self.conn, &plan.change, next.step, e))
    }

    /// What the step was and how to repeat it, unless somebody else changed the
    /// same since the undo. The caller's own later steps are redos of what was
    /// undone before.
    pub(super) fn plan(&self, tx: &Transaction, next: &Next) -> Result<Plan, ApiError> {
        let log = Log::since(tx, next.step)?;
        let changes = log.of(next.step);
        let caller = storage::caller();
        for change in &changes {
            if let Some(later) = log.changed_since(next.undo, change, &caller) {
                return Err(later_change(tx, change, next.step, later));
            }
        }
        let first = changes.first().cloned();
        let change = first.ok_or_else(|| ApiError::conflict("this step wrote nothing."))?;
        let again = call(tx, &changes).map_err(|e| self.on_the_task(tx, &change, next.step, e))?;
        Ok(Plan {
            change,
            again,
            seen: storage::end_of_log(tx)?,
        })
    }

    fn on_the_task(&self, conn: &Connection, change: &Change, step: i64, e: ApiError) -> ApiError {
        let why = match self.task_by_id_on(conn, &change.entity_id) {
            Ok(task) => naming(&task, e.message),
            Err(_) => e.message,
        };
        ApiError {
            message: format!("step {step} (`{}`) cannot be redone: {why}", change.op),
            ..e
        }
    }
}

fn changes_nothing() -> ApiError {
    ApiError::conflict("it would change nothing now.")
}

/// Before a write is kept: whether to keep it. A redo has to have written what the
/// step had, and a rehearsal (`event.steps`) is never kept. The answer is read here
/// too, because nothing may fail once it is kept.
pub(in crate::engine) fn may_keep(tx: &Transaction) -> Result<bool, ApiError> {
    let Some((step, made)) = storage::redone() else {
        return Ok(true);
    };
    let made = made.ok_or_else(changes_nothing)?;
    require_same(tx, step, made)?;
    let events = events_of(tx, made)?;
    let wrote = json!({ "step": made, "tasks": tasks_of(tx, &events)?, "events": events });
    Ok(storage::keeps_redo(wrote))
}

/// The undo that a `redo` of the caller would take, or why there is none.
/// From the end of the log back, over what `caller` did: a redo uses up the undo
/// of the step it did again, and the first undo that is left is the next one. A
/// change that is neither ends the walk.
pub(super) fn next_redo(conn: &Connection) -> Result<Result<Next, ApiError>, ApiError> {
    let caller = storage::caller();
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
            .filter(|_| change.actor.as_deref() == Some(caller.as_str()))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dispatch(e: &Engine, method: &str, params: &Value) {
        crate::dispatch(e, method, params).unwrap();
    }

    /// Two shells of one person both choose the same undo. The second finds at
    /// its write that the log moved.
    #[test]
    fn one_undo_is_redone_once() {
        let e = Engine::open_in_memory().unwrap();
        dispatch(&e, "task.add", &json!({ "title": "t" }));
        let more = json!({ "ref": 1, "delta": "1h", "reason": "r" });
        dispatch(&e, "task.adjust_tracked", &more);
        dispatch(&e, "event.revert", &json!({}));

        let tx = e.conn.unchecked_transaction().unwrap();
        let next = next_redo(&tx).unwrap().unwrap();
        let plan = e.plan(&tx, &next).unwrap();
        drop(tx);
        e.event_redo().unwrap();
        let end = storage::end_of_log(&e.conn).unwrap();
        let refused = e.redo(&next, &plan, false).unwrap_err().message;
        assert!(refused.contains("the store changed while"), "{refused}");
        assert_eq!(storage::end_of_log(&e.conn).unwrap(), end);
        let task = e.task_get(&json!({ "ref": 1 })).unwrap();
        assert_eq!(task["tracked"], "PT1H");
    }

    /// `task.done` reads its hints after its commit, and that can fail.
    #[test]
    fn a_failure_after_the_commit_does_not_say_that_nothing_was_redone() {
        let e = Engine::open_in_memory().unwrap();
        dispatch(&e, "task.add", &json!({ "title": "t" }));
        dispatch(&e, "tag.add", &json!({ "ref": 1, "tags": ["x"] }));
        dispatch(&e, "event.revert", &json!({}));

        let tx = e.conn.unchecked_transaction().unwrap();
        let next = next_redo(&tx).unwrap().unwrap();
        let mut plan = e.plan(&tx, &next).unwrap();
        drop(tx);
        plan.again.run = |e, p| {
            e.tag_add(p)?;
            Err(ApiError::internal("after the commit"))
        };
        let wrote = e.redo(&next, &plan, false).unwrap();
        assert_eq!(wrote["events"][0]["op"], "tag.add");
        let task = e.task_get(&json!({ "ref": 1 })).unwrap();
        assert_eq!(task["tags"], json!(["x"]));
    }
}
