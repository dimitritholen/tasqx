//! Tests for `task.brief` (D136) — the one read that answers "what do I need
//! before starting this".
//!
//! Driven through `dispatch`, like `tests/memory.rs` and `tests/outcomes.rs`,
//! so the D33 params gate is exercised with the engine.
//!
//! The load-bearing case here is `a_task_word_that_matches_one_document_finds_it`:
//! `memory.search` turns every word of a plain query into a required quoted
//! phrase, so a query derived from a task title and handed to it unchanged
//! would be five ANDed terms and would answer `count: 0` on a store that holds
//! exactly the document the agent needed. A derived query is a bag of the
//! task's own words, not a statement of what the caller wants, so it has to be
//! a disjunction — and that difference is the whole reason this is a method
//! rather than something a caller composes.
//!
//! Each module in `brief/` holds one part of the answer; the two helpers most of
//! them use stand here.

mod common;

#[path = "brief/page.rs"]
mod page;
#[path = "brief/query.rs"]
mod query;
#[path = "brief/record.rs"]
mod record;
#[path = "brief/rulings.rs"]
mod rulings;
#[path = "brief/scope.rs"]
mod scope;

use common::call;
use serde_json::{json, Value};
use tasqx_core::Engine;

fn brief(e: &Engine, r: i64) -> Value {
    call(e, "task.brief", json!({ "ref": r })).expect("task.brief")
}

fn hit_titles(out: &Value) -> Vec<String> {
    out["memory"]["hits"]
        .as_array()
        .expect("hits is an array")
        .iter()
        .map(|h| h["title"].as_str().unwrap_or_default().to_string())
        .collect()
}
