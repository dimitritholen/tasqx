//! The engine: domain logic + the mutation/query methods behind every API
//! method (DESIGN.md §2, §4).
//!
//! One `Engine` owns one SQLite connection. Every mutating method opens an
//! immediate transaction via `begin_mutation` (so the public API can take
//! `&self` per DESIGN's `dispatch(&Engine, ...)` shape), performs its state change AND
//! writes the corresponding event row, then commits. If anything fails before
//! `commit`, the transaction drops and rolls back — leaving no state change and
//! no event. State and history therefore move together, always.

mod annotation_row;
mod columns;
mod commands;
mod dependency_path;
mod event_log;
mod field_merge;
mod git;
mod graph;
mod guarded;
mod import_fields;
mod list_fields;
mod list_sort;
mod memory;
mod merge_removals;
mod mutation;
mod notes;
mod project_lookup;
mod project_upsert;
mod projects;
mod recur_dedupe;
mod relationships;
mod reminder;
pub mod replay;
mod reports;
mod resolve;
mod rulings;
mod similar;
mod snapshot;
mod store_info;
pub mod task;
mod task_json;
mod tokens;
mod transfer;
mod undo;
mod vectors;
mod vocabulary;

#[cfg(test)]
mod tests;

/// D138's check-state vocabulary, re-exported beside the other closed
/// vocabularies this module publishes ([`SUMMARY_GROUP_BY`],
/// `OUTCOME_METRICS`, [`MEMORY_SCOPES`]) so the MCP schema renders its `enum`
/// from the list the engine validates against.
pub use notes::{note_first_words, turns_text};
pub use relationships::CHECK_STATES;

/// D160's node vocabulary and link registry, published beside the other closed
/// vocabularies for the same reason: one list the engine validates against, and
/// no second copy for a surface to render from.
pub use graph::{NodeType, LINK_RELATIONS};

pub use git::GIT_EVENTS;
pub use import_fields::{IMPORT_ANNOTATION_KEYS, IMPORT_TASK_KEYS, IMPORT_TOKEN_KEYS};
pub(crate) use import_fields::{
    IMPORT_CHECK_KEYS, IMPORT_DOC_KEYS, IMPORT_EVENT_KEYS, IMPORT_LINK_KEYS, IMPORT_PROJECT_KEYS,
};
pub use list_fields::TASK_FIELDS;
pub use list_sort::SORT_KEYS;
pub(crate) use memory::{import_looking_between, import_request};
pub use memory::{
    SessionDoc, SessionRulings, MEMORY_MIN_SIMILARITY, MEMORY_SCOPES, MEMORY_SEARCH_MODES,
};
pub use notes::{NOTE_LIST_STATUSES, NOTE_PROMOTE_TARGETS, NOTE_STATUSES};
pub(crate) use project_lookup::shell_quote;
pub use rulings::STANDING_RULINGS_BUDGET;
pub(crate) use store_info::switch_asked;
pub use task_json::task_to_json;
pub use undo::{NOT_UNDOABLE, UNDOABLE_OPS};
pub(crate) use vocabulary::{
    BRIEF_MEMORY_LIMIT, DEFAULT_PROJECT_KEY, MEMORY_SEARCH_LIMIT, MEMORY_SEARCH_MAX_LIMIT,
    OUTCOME_METRICS,
};
pub use vocabulary::{STANDING_SOFT_CAP, STANDING_TITLE_MAX, SUMMARY_GROUP_BY, SUMMARY_METRICS};

use annotation_row::write_note;
use columns::{
    columns_json, nullable_duration, nullable_string, nullable_when, opt_moment, opt_when,
    update_column,
};
use dependency_path::reaches;
use import_fields::{import_field, import_keys, import_shape};
use list_fields::{fields_want_depends_on, fields_want_tokens, parse_fields};
use list_sort::{by_name, compare_by, parse_sort, SortKey};
use project_lookup::{require_live_project, validate_filter_projects};
use project_upsert::{upsert_project, UpsertedProject};
use resolve::ref_param;
use snapshot::{TaskSnapshot, SNAPSHOT_QUERY_COUNT};
use task_json::{flag_unrecognized_status, list_row_json, RowFacts};

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use jiff::Timestamp;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::datetime::{
    self, duration_secs, is_future_at, iso_duration, now, parse_ts, seconds_between,
    signed_iso_duration,
};
use crate::error::ApiError;
use crate::filter::{is_overdue, ClaimCtx, Filter, MatchCtx};
use crate::params::{
    opt_array, opt_bool, opt_i64, opt_str, opt_str_array, opt_str_nonempty, opt_u64, req_array,
    req_i64, req_object, req_str, req_str_lookup, req_str_value, require_all,
};
use crate::recur;
use crate::remind;
use crate::storage::{
    self, alloc_short_id, bump_short_id_floor, clear_config, ensure_tag_link, get_config,
    insert_event, map_task_row, map_task_row_at, normalize_tags, set_config, task_tags, TASK_COLS,
};
use crate::types::{effective_status, Entity, Priority, Status, Task};
use crate::urgency;

/// The core engine. Cheap to construct; holds one open store connection.
pub struct Engine {
    conn: Connection,
    /// D196: this process's copy of the semantic index (`engine/vectors.rs`).
    vectors: vectors::VectorCell,
    /// D237: the open tasks embedded so far, so an add embeds only what changed.
    similar: similar::SimilarCell,
    /// D227, task #18: tasks briefed whose `briefed` record a held write lock
    /// or a read-only store refused, written by the next record that gets
    /// through.
    unrecorded_briefs: RefCell<BTreeMap<String, Option<String>>>,
    /// D359: how long an active task may be silent, `None` for no bound.
    stalled_after: fn() -> Option<jiff::SignedDuration>,
    /// A test's rendezvous between an add's write and its comparison (D277).
    #[cfg(test)]
    rendezvous: RefCell<Option<similar::WriteSide>>,
}

impl Engine {
    /// Open (creating if needed) a file-backed store.
    pub fn open(path: &str) -> Result<Engine, ApiError> {
        Ok(Engine {
            conn: storage::open(path)?,
            vectors: Default::default(),
            similar: Default::default(),
            unrecorded_briefs: Default::default(),
            stalled_after: || Some(task::DEFAULT_STALLED_AFTER),
            #[cfg(test)]
            rendezvous: Default::default(),
        })
    }

    /// Open an EXISTING file-backed store for reading only.
    ///
    /// Every read method on this type works against the result; every mutating
    /// one fails at `begin_mutation`, because SQLite refuses the write rather
    /// than because anything here checked. That is the point: the guarantee is
    /// enforced by the connection's open flags, so it cannot be lost by a new
    /// method forgetting to consult a boolean. See
    /// [`storage::open_read_only`] for the properties and the accepted WAL
    /// limitation.
    pub fn open_read_only(path: &str) -> Result<Engine, ApiError> {
        Ok(Engine {
            conn: storage::open_read_only(path)?,
            vectors: Default::default(),
            similar: Default::default(),
            unrecorded_briefs: Default::default(),
            stalled_after: || Some(task::DEFAULT_STALLED_AFTER),
            #[cfg(test)]
            rendezvous: Default::default(),
        })
    }

    /// Open an ephemeral in-memory store (tests).
    pub fn open_in_memory() -> Result<Engine, ApiError> {
        Ok(Engine {
            conn: storage::open_in_memory()?,
            vectors: Default::default(),
            similar: Default::default(),
            unrecorded_briefs: Default::default(),
            stalled_after: || Some(task::DEFAULT_STALLED_AFTER),
            #[cfg(test)]
            rendezvous: Default::default(),
        })
    }

    /// Direct read access to the connection (read-only helpers, tests).
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Mutable access to the connection, for the handle-level calls rusqlite
    /// only offers on `&mut self` — 0.41's `busy_handler` is the one that
    /// forces this to exist (D258). Nothing in the engine itself needs it:
    /// every mutation goes through `begin_mutation`, which keeps the `&self`
    /// shape via `Transaction::new_unchecked`.
    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// D314: `memory.refresh` on this connection with its lock wait cut to at
    /// most `wait` for the call, then put back, so a held writer costs the
    /// sweep a `conflict` within `wait` rather than the store's full wait.
    pub(crate) fn memory_refresh_waiting_at_most(
        &self,
        p: &Value,
        wait: std::time::Duration,
    ) -> Result<Value, ApiError> {
        let was: i64 = self
            .conn
            .pragma_query_value(None, "busy_timeout", |r| r.get(0))?;
        let was = std::time::Duration::from_millis(u64::try_from(was).unwrap_or(0));
        self.conn.busy_timeout(wait.min(was))?;
        let result = self.memory_refresh(p);
        self.conn.busy_timeout(was)?;
        result
    }
}
