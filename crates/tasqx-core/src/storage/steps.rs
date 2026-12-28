//! The numbered steps behind `event.steps` (D390): every event one call
//! writes carries the number of that call.
//!
//! All of it stays in this file: a step is a number here, so `store.export`
//! writes neither these tables nor `events.step`.

use std::cell::RefCell;

use rusqlite::{params, Connection, Transaction};

use super::migrations::add_column_if_missing;
use crate::error::ApiError;

/// These bring in files or another computer's work: nobody's step here.
const NO_STEP: [&str; 3] = ["store.import", "memory.import", "memory.refresh"];

/// The person, on whichever screen: what a call that names no actor is.
pub(crate) const PERSON: &str = "user";

struct Call {
    actor: String,
    step: Option<i64>,
    redo: Option<Redo>,
}

/// What `redo` runs again (D394), while it does.
pub(crate) struct Redo {
    /// The step that was undone.
    pub(crate) step: i64,
    /// The end of the log when `redo` looked at what is in the way.
    pub(crate) seen: i64,
    /// Run it to see whether it goes, and keep nothing.
    pub(crate) rehearse: bool,
}

impl Redo {
    /// Before the first write, in the transaction that has the write lock: the
    /// look was outside it, so nobody may have written since. The text that this
    /// brings back goes from the side table, or it would outlive the new note.
    fn begin(&self, tx: &Transaction) -> Result<(), ApiError> {
        if self.seen != end_of_log(tx)? {
            return Err(ApiError::conflict(
                "somebody else changed the store while `redo` looked at it. Nothing was changed; \
                 `tasqx redo` tries again.",
            ));
        }
        tx.execute(
            "DELETE FROM undone_notes WHERE annotation_id IN \
             (SELECT json_extract(payload, '$.id') FROM events WHERE step = ?1 UNION ALL \
              SELECT json_extract(c.value, '$.id') FROM events e, \
              json_each(e.payload, '$.checks_before') c WHERE e.step = ?1)",
            [self.step],
        )?;
        Ok(())
    }
}

pub(crate) fn end_of_log(conn: &Connection) -> Result<i64, ApiError> {
    let sql = "SELECT COALESCE(MAX(rowid), 0) FROM events";
    Ok(conn.query_row(sql, [], |r| r.get(0))?)
}

/// What `run` writes is the running call's step, marked as a redo.
pub(crate) fn redoing<T>(redo: Redo, run: impl FnOnce() -> T) -> T {
    // A panic leaves it set, and `OneStep` drops the whole call then.
    CALL.with_borrow_mut(|call| {
        if let Some(call) = call {
            call.redo = Some(redo);
        }
    });
    let out = run();
    CALL.with_borrow_mut(|call| {
        if let Some(call) = call {
            call.redo = None;
        }
    });
    out
}

/// Whether what runs now may not be kept.
pub(crate) fn rehearsing() -> bool {
    CALL.with_borrow(|call| {
        let redo = call.as_ref().and_then(|c| c.redo.as_ref());
        redo.is_some_and(|redo| redo.rehearse)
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

impl Drop for OneStep {
    fn drop(&mut self) {
        CALL.set(self.0.take());
    }
}

/// The step the running call writes under; `None` outside a call, as for a
/// sync, an import and what the daemon does by itself.
pub(super) fn current(tx: &Transaction) -> Result<Option<i64>, ApiError> {
    CALL.with_borrow_mut(|call| {
        let Some(call) = call else {
            return Ok(None);
        };
        if call.step.is_none() {
            let redoes = call.redo.as_ref().map(|redo| redo.step);
            call.redo.as_ref().map_or(Ok(()), |redo| redo.begin(tx))?;
            tx.prepare_cached("INSERT INTO steps(actor, redoes) VALUES (?1, ?2)")?
                .execute(params![call.actor, redoes])?;
            call.step = Some(tx.last_insert_rowid());
        }
        Ok(call.step)
    })
}

/// Forgets a step taken inside a transaction that did not commit, because its
/// number is free again for another process.
pub(crate) struct Uncommitted(Option<i64>);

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

fn taken() -> Option<i64> {
    CALL.with_borrow(|call| call.as_ref().and_then(|c| c.step))
}

/// `undone_notes` holds the text of a note `undo` took back, which is nowhere
/// else (D389). `annotation.remove` takes it out, and so does an import that
/// replaces the task's notes. The evidence of a check that an undone `done` had
/// passed is in it too, under the id of the check, and goes with the check.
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

    /// `redo` looks before it writes. What lands in between stops it at its
    /// first write, and nothing of it is kept.
    #[test]
    fn a_redo_stops_when_the_log_moved_since_it_looked() {
        let e = crate::Engine::open_in_memory().unwrap();
        let add = || e.task_add(&serde_json::json!({ "title": "t" }));
        let _call = one_step("event.redo");
        let again = |seen| {
            let redo = Redo {
                step: 1,
                seen,
                rehearse: false,
            };
            redoing(redo, add)
        };
        let seen = end_of_log(e.conn()).unwrap();
        add().unwrap();
        drop(CALL.replace(None));
        let _call = one_step("event.redo");
        assert!(again(seen).unwrap_err().message.contains("somebody else"));
        let now = end_of_log(e.conn()).unwrap();
        assert_eq!(now, 1);
        again(now).unwrap();
    }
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
