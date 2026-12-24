//! D191: folding duplicate recurrence occurrences into one.
//!
//! Completing a recurring task spawns its next occurrence in the completing
//! store (D2, D170). Two machines that both complete the SAME occurrence each
//! spawn a next one under their own id, so one store imported into the other,
//! plain or `merge`, holds two copies of one piece of work (#776).
//!
//! `store.import` calls [`fold_duplicate_occurrences`] after its tasks,
//! edges, links and events are written, inside its own transaction, so a
//! `dry_run` rolls the fold back with everything else.
//!
//! # What an occurrence is
//!
//! `(spawned_from, due, scheduled)`, NULLs equal: one slot of one rule. Two
//! rows on one slot are one occurrence twice, whoever minted them, so every
//! such group in the store is folded, not only one this import brought a
//! member to; that is what lets every store reach the same state, and each
//! fold is reported, so none of it is silent. `task.done` spawns nothing
//! into a slot that is already filled, so a reopen and a second completion
//! no longer make a pair in one store. Copies on different dates are left
//! alone rather than guessed at.
//!
//! # What the fold keeps
//!
//! The survivor is the lowest id, so every store picks the same one. The
//! status group (`status`, `completed`, `active_since`, the delivery pin)
//! goes to the copy whose log holds the latest status event, D189's rule
//! over the two copies' logs ([`field_merge::group_winner`]), so a stop or a
//! completion on either copy is the last word wherever it lands. Everything
//! else is the survivor's. Tracked time is D189's
//! [`field_merge::merged_tracked`] over the same two logs: what their union
//! counts, each event once by id, plus the larger unexplained residual. The
//! dropped copy's events move onto the survivor, so the next merge reads the
//! same history, a round trip does not count work twice, and work logged on
//! a copy after another store folded it still arrives.
//!
//! # Why moved child rows change id
//!
//! A note, check or token id held by another task refuses the import (#802,
//! #803), and the other store still holds the dropped copy's rows under their
//! old ids. So a moved row takes a UUIDv8 derived from its ORIGINAL id and the
//! survivor: the original's 48-bit time prefix, the rest XORed with a hash of
//! the survivor. The XOR is its own inverse, so a row derived onto one copy
//! and folded again is traced back to its original first, and every fold path
//! ends on the same id. A live note, or a check with the same body, state and
//! evidence, that the survivor already holds is the D170 spawn copy and is
//! dropped rather than doubled.

use super::*;

mod copies;
mod fold;
mod folded_ids;
mod moved_rows;
#[cfg(test)]
mod tests;

pub(super) use fold::fold_duplicate_occurrences;
pub(super) use folded_ids::{id_on, original_id};
