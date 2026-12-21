//! Tests for the D160 graph layer: the shared node-reference parser, the
//! explicit `link.add` / `link.remove` / `link.list` family, and the bounded
//! `graph.query` projection built over both.
//!
//! Driven through `dispatch` so the D33 params gate is exercised with the
//! engine, the way `tests/memory.rs` drives the memory subsystem. Each module
//! in `graph/` holds one subject; the stores more than one of them needs are in
//! `support`.

mod common;

#[path = "graph/inferred_edges.rs"]
mod inferred_edges;
#[path = "graph/link_add.rs"]
mod link_add;
#[path = "graph/link_list_and_remove.rs"]
mod link_list_and_remove;
#[path = "graph/query_limits.rs"]
mod query_limits;
#[path = "graph/query_select.rs"]
mod query_select;
#[path = "graph/query_walk.rs"]
mod query_walk;
#[path = "graph/support.rs"]
mod support;
