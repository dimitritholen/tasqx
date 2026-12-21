//! Reports domain methods for Engine: `report.summary` and `report.outcomes`.

use super::*;

mod closing_history;
mod outcome_agg;
mod outcome_row;
mod outcomes;
mod report_params;
mod summary;
mod summary_agg;
mod tracked_intervals;

#[cfg(test)]
mod summary_tests;
