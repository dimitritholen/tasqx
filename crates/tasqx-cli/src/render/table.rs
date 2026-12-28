//! The `task.list` table: rows, columns and the DUE/URG cells shared with
//! the agenda (task #727 split of `render.rs`).

mod cells;
mod cols;
mod dates;
mod empty;
mod health;
mod list;
mod projected;
mod row;
mod stalled;
mod summary;
#[cfg(test)]
mod test_support;
mod triage;

pub(crate) use cells::{cell, num_line, num_widths, tail_fit, truncate};
pub(crate) use cols::{TaskCols, TaskRow};
pub(crate) use dates::{
    calendar_date, day_ago, due_ago, due_cell, field_ts, stamp_cell, typed_clock, weekday_abbrev,
};
pub(crate) use empty::{onboarding_hint, store_is_empty};
#[cfg(test)]
pub(crate) use health::gauges_disagreeing;
pub(crate) use health::store_health_notes;
pub(crate) use list::shell_word;
pub use list::{cut_footer, task_table, task_table_filtered};
pub(crate) use projected::projected_table;
pub(crate) use row::{
    header_line, rail_marker, row_cells, row_line, task_row, urgency_meter, urgency_scale,
};
pub(crate) use stalled::{stalled_footer, stalled_glyph, stalled_note};
pub(crate) use summary::{plural_tasks, table_summary, Summary};
pub use triage::triage_inbox;

#[cfg(test)]
mod tests;
