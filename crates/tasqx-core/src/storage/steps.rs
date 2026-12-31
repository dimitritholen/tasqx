//! The numbered steps behind `event.steps` (D390): every event one call
//! writes carries the number of that call.
//!
//! All of it stays in this file: a step is a number here, so `store.export`
//! writes neither these tables nor `events.step`.

use std::cell::RefCell;

use rusqlite::{params, Connection, Transaction};
use serde_json::Value;

use super::migrations::add_column_if_missing;
use crate::error::ApiError;

/// These bring in files or another computer's work: nobody's step here.
const NO_STEP: [&str; 3] = ["store.import", "memory.import", "memory.refresh"];

/// The person, on whichever screen: what a call that names no actor is.
pub(crate) const PERSON: &str = "user";

struct Call {
    actor: String,
    step: Option<Step>,
    redo: Option<Redo>,
}

#[derive(Clone, Copy)]
struct Step {
    id: i64,
    /// Whether it wrote more than that a commit was seen: `event.steps` leaves
    /// out a step that did not (D390), so no answer names it either (D396).
    listed: bool,
}

/// What `redo` runs again (D394), while it does.
pub(crate) struct Redo {
    /// The step that was undone.
    pub(crate) step: i64,
    /// The end of the log when `redo` looked at what is in the way.
    pub(crate) seen: i64,
    /// Run it to see whether it goes, and keep nothing.
    pub(crate) rehearse: bool,
    /// What it wrote, once its transaction came to the end.
    pub(crate) wrote: Option<Value>,
}

impl Redo {
    /// Before the first write, in the transaction that has the write lock: the
    /// look was outside it, so nobody may have written since. The text that this
    /// brings back goes from the side table, or it would outlive the new note.
    fn begin(&self, tx: &Transaction) -> Result<(), ApiError> {
        if self.seen != end_of_log(tx)? {
            return Err(ApiError::conflict(
                "the store changed while `redo` looked at it. Nothing was changed; \
                 `tasqx redo` tries again.",
            ));
        }
        tx.execute(
            "DELETE FROM undone_notes WHERE annotation_id IN \
             (SELECT json_extract(payload, '$.id') FROM events WHERE step = ?1)",
            [self.step],
        )?;
        Ok(())
    }
}

pub(crate) fn end_of_log(conn: &Connection) -> Result<i64, ApiError> {
    let sql = "SELECT COALESCE(MAX(rowid), 0) FROM events";
    Ok(conn.query_row(sql, [], |r| r.get(0))?)
}

/// Run `run` as a call of its own, whose step is marked as a redo, and answer what
/// it wrote: `None` when that is nothing. A call that is running goes on after it.
pub(crate) fn redoing(
    redo: Redo,
    run: impl FnOnce() -> Result<Value, ApiError>,
) -> Result<Option<Value>, ApiError> {
    let call = Call {
        actor: caller(),
        step: None,
        redo: Some(redo),
    };
    let outer = OneStep(CALL.replace(Some(call)));
    let out = run();
    let wrote = CALL.with_borrow_mut(|call| {
        let Call { step, redo, .. } = call.as_mut()?;
        let redo = redo.as_mut()?;
        // A step that is here is committed: what `run` failed at after that does not
        // take it back.
        redo.wrote
            .take()
            .filter(|_| step.is_some() || redo.rehearse)
    });
    let step = taken();
    drop(outer);
    // The redo is what the outer call wrote: `event.redo` has no other step.
    CALL.with_borrow_mut(|call| {
        if let Some(call) = call {
            call.step = step.or(call.step);
        }
    });
    match wrote {
        Some(wrote) => Ok(Some(wrote)),
        None => out.map(|_| None),
    }
}

/// While the transaction of a redo comes to the end: the step it does again, and
/// the one it wrote.
pub(crate) fn redone() -> Option<(i64, Option<i64>)> {
    CALL.with_borrow(|call| {
        let call = call.as_ref()?;
        Some((call.redo.as_ref()?.step, call.step.map(|step| step.id)))
    })
}

/// Hold what the redo `wrote` for its answer, and say whether the store keeps it.
pub(crate) fn keeps_redo(wrote: Value) -> bool {
    CALL.with_borrow_mut(|call| {
        let redo = call.as_mut().and_then(|call| call.redo.as_mut());
        redo.is_none_or(|redo| {
            redo.wrote = Some(wrote);
            !redo.rehearse
        })
    })
}

thread_local! {
    /// The call running on this thread, for the reason `ACTOR` is one.
    static CALL: RefCell<Option<Call>> = const { RefCell::new(None) };
}

/// What `method` writes until this is dropped shares one step, taken when it
/// first writes, by whoever the actor is now. A claim made inside the call has
/// its holder as actor, and the step stays with the caller.
pub(crate) fn one_step(method: &str) -> OneStep {
    let actor = actor_now();
    let call = (!NO_STEP.contains(&method)).then_some(Call {
        actor,
        step: None,
        redo: None,
    });
    OneStep(CALL.replace(call))
}

fn actor_now() -> String {
    match super::events::current_actor() {
        // The board is a screen of the same person.
        Some(actor) if actor != crate::board::ACTOR => actor,
        _ => PERSON.to_string(),
    }
}

/// Whose steps the running call may take back without naming one (D391).
pub(crate) fn caller() -> String {
    CALL.with_borrow(|call| call.as_ref().map(|c| c.actor.clone()))
        .unwrap_or_else(actor_now)
}

/// The call that ran before, put back on unwind too: the daemon catches a
/// panicking dispatch and keeps the thread.
pub(crate) struct OneStep(Option<Call>);

impl OneStep {
    /// The step that the call running under this guard wrote and committed.
    pub(crate) fn wrote(&self) -> Option<i64> {
        taken().filter(|step| step.listed).map(|step| step.id)
    }
}

impl Drop for OneStep {
    fn drop(&mut self) {
        CALL.set(self.0.take());
    }
}

/// The step the running call writes `op` under; `None` outside a call, as for a
/// sync, an import and what the daemon does by itself.
pub(super) fn current(tx: &Transaction, op: &str) -> Result<Option<i64>, ApiError> {
    CALL.with_borrow_mut(|call| {
        let Some(call) = call else {
            return Ok(None);
        };
        let mut step = match call.step {
            Some(step) => step,
            None => {
                let redoes = call.redo.as_ref().map(|redo| redo.step);
                call.redo.as_ref().map_or(Ok(()), |redo| redo.begin(tx))?;
                tx.prepare_cached("INSERT INTO steps(actor, redoes) VALUES (?1, ?2)")?
                    .execute(params![call.actor, redoes])?;
                Step {
                    id: tx.last_insert_rowid(),
                    listed: false,
                }
            }
        };
        step.listed |= op != "git.ref";
        call.step = Some(step);
        Ok(Some(step.id))
    })
}

/// Forgets a step taken inside a transaction that did not commit, because its
/// number is free again for another process.
pub(crate) struct Uncommitted(Option<Step>);

impl Uncommitted {
    pub(crate) fn begin() -> Uncommitted {
        Uncommitted(taken())
    }

    pub(crate) fn commit(mut self) {
        self.0 = taken();
    }
}

impl Drop for Uncommitted {
    fn drop(&mut self) {
        CALL.with_borrow_mut(|call| {
            if let Some(call) = call {
                call.step = self.0;
            }
        });
    }
}

fn taken() -> Option<Step> {
    CALL.with_borrow(|call| call.as_ref().and_then(|c| c.step))
}

/// `undone_notes` holds the text of a note `undo` took back, which is nowhere
/// else (D389). `annotation.remove` takes it out, and so does an import that
/// replaces the task's notes.
pub(super) fn migrate_steps(conn: &Connection) -> Result<(), ApiError> {
    add_column_if_missing(conn, "events", "step", "INTEGER")?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS steps (
            id    INTEGER PRIMARY KEY,
            actor TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_events_step ON events(step) WHERE step IS NOT NULL;
        CREATE TABLE IF NOT EXISTS undone_notes (
            annotation_id TEXT PRIMARY KEY,
            body          TEXT NOT NULL
        );",
    )?;
    // The step that this one did again (D394).
    add_column_if_missing(conn, "steps", "redoes", "INTEGER")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::storage::{insert_event, open_in_memory};
    use crate::types::Entity;

    /// A call that rolls one transaction back and commits the next must not
    /// write under the number the first one gave up.
    #[test]
    fn a_number_from_a_rolled_back_transaction_is_not_used_again() {
        let conn = open_in_memory().unwrap();
        let write = |keep: bool| {
            let tx = conn.unchecked_transaction().unwrap();
            let step = Uncommitted::begin();
            insert_event(&tx, Entity::Task, "t", "add", &serde_json::json!({})).unwrap();
            if keep {
                tx.commit().unwrap();
                step.commit();
            }
        };
        let step = one_step("task.add");
        write(false);
        write(true);
        write(true);
        drop(step);
        let one = "SELECT (SELECT COUNT(*) FROM steps), COUNT(*), COUNT(DISTINCT s.id) \
                   FROM events e JOIN steps s ON s.id = e.step";
        let counts: (i64, i64, i64) = conn
            .query_row(one, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(counts, (1, 2, 1));
    }
}
