//! `event.revert` — the undo safety net (DESIGN.md §5 example 12, §10).
//!
//! # The three rules undo exists to keep
//!
//! **1. Undo never rewrites or deletes an event.** It appends a *compensating*
//! mutation, so the log reads "X happened, then it was undone" rather than "X
//! never happened". D3 builds sync on this log and `event.list` is the audit
//! trail; a history that quietly loses rows is a history no consumer can trust,
//! and a peer that already replicated the removed row would never learn it was
//! meant to be gone.
//!
//! **2. Only a closed, explicit set of operations is undoable** —
//! [`UNDOABLE_OPS`]. Everything else refuses BY NAME and says what
//! taking it back would actually have required, from [`NOT_UNDOABLE`]. Guessing
//! an inverse is how an undo silently corrupts a store: most of the ops here
//! record what the caller ASKED for, not what changed, and the two differ
//! exactly where it hurts (see `tag.add` and `dependency.add` in `ops.rs`).
//!
//! **3. A compound effect is undone atomically or not at all.** Completing a
//! recurring task spawns the next occurrence and `task.done` can record a token
//! measurement in the same transaction; undoing the completion while leaving
//! either behind is a store nobody asked for. D215 therefore undoes a
//! completion together with its untouched spawn, and refuses when the spawn was
//! touched or a measurement was recorded, naming which.
//!
//! # Which step, and why its inverses are exact (D391)
//!
//! A step is what one call wrote (D390). `undo` takes back the caller's newest
//! one that is not undone, or the one it is given, as a whole.
//!
//! **An inverse is exact while nothing later wrote what it writes.** So before
//! the first write each change of the step is compared with every later change
//! (`touched.rs`), by anybody: the same field group, tag, note, edge, checks or
//! tracked time is a refusal that names the later step. A change and its undo
//! cancel each other out. The inverses then check the row itself, because
//! another program can write to the store without the log.
//!
//! **"Later" means appended later, not sorted higher (#422).** The order is
//! `rowid`, SQLite's own record of how the rows arrived. `id` reads like the
//! right key, since the engine mints UUIDv7 and those sort by time, but
//! `store.import` replays an event under the id its document carried. `ts`
//! cannot order either: it is TEXT whose fractional second is omitted when zero.
//!
//! **What has no step is not taken back**: a sync, an import, an older tasqx.
//! `undo` looks past it, and the answer counts it (`passed_over`). The log
//! cannot tell an import that somebody ran from a sync, which would block undo
//! each time it brings a change.
//!
//! **A verb that changed nothing writes no event**, so `undo` after an `undep`
//! of an edge that never was takes back the change before it. It has no way to
//! know which command the user meant. The answer names the operation, the task
//! and what it restored, so the reader can see it. Pinned by
//! `undo_reaches_past_a_command_that_answered_ok_without_recording_anything`.
//!
//! **What it covers: task edits.** Projects and memory docs are named things a
//! user re-states in one word (`tasqx use work`, `tasqx memory rm <id>`), and
//! both carry effects the log does not fully record — archiving may also have
//! cleared the store's default project, and a `memory.add` written by
//! `memory.import` replaced a same-source doc whose text is already gone. Task
//! edits are the ones made in bulk and by muscle memory, and the ones where
//! "what exactly did that just change?" is hard to answer afterwards.

use super::*;

mod add;
mod again;
mod annotations;
mod change;
mod clock;
mod completion;
mod counts;
mod log;
mod modify;
mod ops;
pub(super) mod redo;
mod refusals;
mod relations;
mod revert;
mod same;
mod start;
mod status;
mod steps;
mod touched;
mod way_back;

#[cfg(test)]
#[path = "../../tests/support/steps.rs"]
mod test_steps;

/// `event.revert` after writes that did not go through `dispatch`.
#[cfg(test)]
pub(super) fn revert(e: &Engine, params: &Value) -> Result<Value, ApiError> {
    test_steps::number_steps(&e.conn);
    crate::dispatch(e, "event.revert", params)
}

pub(super) use completion::delete_occurrence;
pub use ops::{NOT_UNDOABLE, UNDOABLE_OPS};
