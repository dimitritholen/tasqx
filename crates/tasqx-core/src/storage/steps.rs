//! The numbered steps behind `event.steps` (D390): every event one call
//! writes carries the number of that call.
//!
//! All of it stays in this file: a step is a number here, so `store.export`
//! writes neither these tables nor `events.step`.

use std::cell::RefCell;

use rusqlite::{Connection, Transaction};

use super::migrations::add_column_if_missing;
use crate::error::ApiError;

/// Written beside what a call does rather than by it, so they are no step and
/// `undo` looks past them: a brief that was read, and a commit that was seen.
pub(crate) const BESIDE_THE_LOG: [&str; 2] = ["briefed", "git.ref"];

/// The person, on whichever screen: what a call that names no actor is.
pub(super) const PERSON: &str = "user";

struct Call {
    actor: String,
    step: Option<i64>,
}

thread_local! {
    /// The call running on this thread, for the reason `ACTOR` is one.
    static CALL: RefCell<Option<Call>> = const { RefCell::new(None) };
}

/// What `method` writes until this is dropped shares one step, taken when it
/// first writes, by whoever the actor is now. A claim made inside the call has
/// its holder as actor, and the step stays with the caller.
pub(crate) fn one_step(method: &str) -> OneStep {
    let actor = match super::events::current_actor() {
        // The board is a screen of the same person.
        Some(actor) if actor != crate::board::ACTOR => actor,
        _ => PERSON.to_string(),
    };
    // An import is another computer's work, or a file's: nobody's step here.
    let call = (method != "store.import").then_some(Call { actor, step: None });
    OneStep(CALL.replace(call))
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
            tx.prepare_cached("INSERT INTO steps(actor) VALUES (?1)")?
                .execute([&call.actor])?;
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
/// else (D389). Only `annotation.remove` takes it out.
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
