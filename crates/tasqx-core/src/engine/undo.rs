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
//! # Two decisions made here, and why
//!
//! **How far back: exactly one step, the newest row in the whole log.** Not a
//! bounded walk, and not scoped to a task. This is not caution, it is what makes
//! the five inverses provably exact: *nothing has happened since*, so the state
//! each inverse writes back is the state that operation found. The moment undo
//! reaches past the newest event — whether by walking to the newest *undoable*
//! one, or by scoping to `#42` and skipping whatever happened elsewhere — later
//! events may have read or overwritten the very fields it is about to restore,
//! and the inverse becomes a guess dressed up as a guarantee. Dependency edges
//! make that concrete: an edge spans two tasks, so "the last event on #42" can
//! be undone by a change recorded against #7.
//!
//! **And "newest" means appended last, not sorted highest (#422).** The row is
//! chosen by `rowid`, SQLite's own record of the order the rows arrived, rather
//! than by `id`. `id` reads like the right key — the engine mints UUIDv7, and
//! UUIDv7 sorts by time — but the engine is not the only writer: `store.import`
//! replays an event under the id its document carried, so an id no clock here
//! ever minted can sit in the log for good, and one above `f` outranks every
//! write made after it for the life of the store. `event.list` still orders by
//! id, which is a display of the audit trail and survives a row out of place;
//! this is a mutation, and the same mistake either refuses the user's own last
//! change by somebody else's name or, where the foreign row happens to carry an
//! undoable op, reverses that instead and reports it as a success.
//!
//! One consequence of the same rule is worth stating rather than discovering:
//! an import writes an event per row it touches, so `undo` straight after one
//! refuses, naming `import`. That is this section doing its job — an import IS
//! something that has happened since, and the five inverses are exact only
//! while nothing has.
//!
//! The cost is stated rather than hidden: `undo` twice in a row is a refusal,
//! because the newest event is then the `undo` itself, and `undo` is not in the
//! closed set. There is no redo.
//!
//! **And the second cost, which is easier to miss.** "The newest event" is not
//! the same as "the last command you typed". A verb that changed nothing writes
//! no event — that is the rule every mutation here follows and the one the
//! whole-surface guard in tests/engine/source_scans.rs enforces — so a command that answered
//! ok while doing nothing is invisible to undo, which then reverses the change
//! BEFORE it. Two verbs reach that state deliberately: `dependency.remove` on an
//! edge that is not there (a documented no-op, relationships/dependencies.rs) and `task.start`
//! on a task already running (idempotent, task/start.rs). Type `undep 1 2` against an
//! edge that never existed and then `undo`, and undo takes back the annotation
//! you wrote before it.
//!
//! That is not fixed by teaching undo to guess which command the user meant —
//! it has no session and no way to know. It is fixed by the answer: undo names
//! the operation, the task and what it restored precisely so the reader can see
//! it hit something other than what they were aiming at, while the text it
//! removed is still in the answer and still in the log's payload. The property
//! is pinned by
//! `undo_reaches_past_a_command_that_answered_ok_without_recording_anything`,
//! so it cannot drift into being untrue in either direction unnoticed.
//!
//! **What it covers: task edits.** Projects and memory docs are named things a
//! user re-states in one word (`tasqx use work`, `tasqx memory rm <id>`), and
//! both carry effects the log does not fully record — archiving may also have
//! cleared the store's default project, and a `memory.add` written by
//! `memory.import` replaced a same-source doc whose text is already gone. Task
//! edits are the ones made in bulk and by muscle memory, and the ones where
//! "what exactly did that just change?" is hard to answer afterwards.

use super::*;

mod annotations;
mod clock;
mod completion;
mod counts;
mod modify;
mod newest;
mod ops;
mod relations;
mod revert;
mod status;
mod steps;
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
