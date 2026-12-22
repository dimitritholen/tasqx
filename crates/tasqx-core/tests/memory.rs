//! Tests for the D41 memory subsystem: `memory.add` / `memory.search` /
//! `memory.remove` over FTS5, driven through `dispatch` so the D33 params gate
//! is exercised along with the engine.
//!
//! Each module in `memory/` holds one subject; what more
//! than one of them needs is in `memory/support.rs`.

mod common;

#[path = "memory/docs.rs"]
mod docs;
#[path = "memory/fallback.rs"]
mod fallback;
#[path = "memory/fts_index.rs"]
mod fts_index;
#[path = "memory/hybrid.rs"]
mod hybrid;
#[path = "memory/import.rs"]
mod import;
#[path = "memory/import_path.rs"]
mod import_path;
#[path = "memory/list.rs"]
mod list;
#[path = "memory/modes.rs"]
mod modes;
#[path = "memory/origin.rs"]
mod origin;
#[path = "memory/query.rs"]
mod query;
#[path = "memory/refresh.rs"]
mod refresh;
#[path = "memory/results.rs"]
mod results;
#[path = "memory/scope.rs"]
mod scope;
#[path = "memory/sources.rs"]
mod sources;
#[path = "memory/stale.rs"]
mod stale;
#[path = "memory/standing.rs"]
mod standing;
#[path = "memory/support.rs"]
mod support;
#[path = "memory/verbatim_sources.rs"]
mod verbatim_sources;
