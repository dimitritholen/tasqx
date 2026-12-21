//! Token-accounting domain methods for Engine
//! (DESIGN.md §10, backlog #11).
//!
//! `token_usage` rows are per-task child records like annotations, with one
//! deliberate difference: recording a measurement does NOT bump the task's
//! `rev`/`modified`. See [`Engine::token_add`].

use super::*;

mod add;
mod attribute;
mod measurement;
mod otlp_buffer;
mod recompute;
mod remove;
mod rollup;

use attribute::has_attributed_event;
pub(super) use measurement::{
    measurement_from_row, opt_token_count, record_token_usage, refuse_total_beside_split,
    NewTokenUsage, TOKEN_COLS,
};
use rollup::buckets;
pub(super) use rollup::{bucket_json, measurement_totals, rollup_measurements};
