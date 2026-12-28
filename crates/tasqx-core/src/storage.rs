//! Storage layer: connection setup, embedded schema migration, and the small
//! row-level primitives the engine builds mutations from (DESIGN.md §2, §3).
//!
//! Design invariants enforced here:
//!  * SQLite opened in **WAL** mode with a `busy_timeout` so racing one-shot
//!    invocations wait briefly instead of erroring.
//!  * `short_id` is minted from a monotonic counter in the `meta` table — it is
//!    stable forever and never recycled (§12-D4).
//!  * The `events` table is append-only; every mutation writes exactly one row
//!    per changed entity *in the same transaction* as the state change. That
//!    coupling is the whole point of the layer, so the insert helper lives here.

mod config;
mod events;
mod memory_index;
mod migrations;
mod open;
mod schema;
mod search_body;
mod short_ids;
mod stale_models;
mod steps;
mod tags;
mod task_row;
mod upgrade;
mod vector_index;

#[cfg(test)]
mod tests;

pub use config::clear_config;
pub(crate) use config::{get_config, set_config, STORE_ID_KEY};
pub use events::{already_reminded, event_id_floor, insert_event, reminded_keys};
pub(crate) use events::{as_actor, current_actor, NOT_UNDONE};
pub use open::{open, open_in_memory, open_read_only};
pub use short_ids::alloc_short_id;
pub(crate) use short_ids::{alloc_note_short_id, bump_note_short_id_floor, bump_short_id_floor};
pub(crate) use steps::{
    caller, end_of_log, keeps_redo, one_step, redoing, redone, Redo, Uncommitted, PERSON,
};
pub use tags::normalize_tags;
pub(crate) use tags::{ensure_tag_link, task_tags};
pub use task_row::map_task_row_at;
pub(crate) use task_row::{map_task_row, TASK_COLS};
