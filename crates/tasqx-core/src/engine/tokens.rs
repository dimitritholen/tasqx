//! Token-accounting domain methods for Engine
//! (DESIGN.md §10, backlog #11).
//!
//! `token_usage` rows are per-task child records like annotations, with one
//! deliberate difference: recording a measurement does NOT bump the task's
//! `rev`/`modified`. See [`Engine::token_add`].

use super::*;

mod add;
mod attribute;
mod correct;
mod measurement;
mod otlp_buffer;
mod recompute;
mod remove;
mod reporter;
mod rollup;
mod settle;

use attribute::has_attributed_event;
pub(super) use correct::Keys;
pub(super) use measurement::{
    insert_measurement, measurement_from_row, opt_token_count, record_token_usage,
    refuse_total_beside_split, restore_measurement, NewTokenUsage, TOKEN_COLS,
};
use reporter::reported_by;
use rollup::buckets;
pub(super) use rollup::{bucket_json, measurement_totals, rollup_measurements};
pub(super) use settle::Corrections;
