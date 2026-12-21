//! Core behavioral tests (the ones the brief requires):
//!  * storage round-trip
//!  * lifecycle transitions + an invalid transition => conflict
//!  * the same-transaction event-log invariant (commit => exactly one event;
//!    rollback => no event), per-op for the dependency edges and as a
//!    whole-surface floor for every handler that opens a mutation
//!  * an end-to-end envelope integration test
//!
//! Each module in `engine/` holds one subject; what more than one of them needs
//! is in `support`.

mod common;
#[path = "../src/engine_sources.rs"]
mod engine_sources;
#[path = "support/rust_source.rs"]
mod rust_source;

#[path = "engine/annotation_remove.rs"]
mod annotation_remove;
#[path = "engine/dependencies.rs"]
mod dependencies;
#[path = "engine/envelope.rs"]
mod envelope;
#[path = "engine/event_log.rs"]
mod event_log;
#[path = "engine/expected_rev.rs"]
mod expected_rev;
#[path = "engine/lifecycle.rs"]
mod lifecycle;
#[path = "engine/params.rs"]
mod params;
#[path = "engine/read_scope.rs"]
mod read_scope;
#[path = "engine/source_scans.rs"]
mod source_scans;
#[path = "engine/support.rs"]
mod support;
#[path = "engine/tags.rs"]
mod tags;
#[path = "engine/task_fields.rs"]
mod task_fields;
#[path = "engine/undo.rs"]
mod undo;
#[path = "engine/undo_refusals.rs"]
mod undo_refusals;
