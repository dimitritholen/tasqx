//! Task domain methods for Engine, one file per verb or per shared part.

use super::*;

mod add;
mod add_answer;
mod add_children;
mod add_params;
mod adjust_tracked;
mod annotations;
mod brief;
mod brief_memory;
mod brief_query;
mod brief_record;
mod bulk;
mod bulk_refused;
mod cancel;
mod claim;
mod claim_state;
mod dependencies;
mod done;
mod done_ask;
mod done_gates;
mod done_hints;
mod field_rules;
mod get;
mod holder;
mod lease;
mod list;
mod list_ask;
mod list_full;
mod list_lean;
mod list_window;
mod modify;
mod modify_plan;
mod move_due;
mod next;
mod note_text;
mod refusal;
mod reopen;
mod snapshot_parts;
mod snapshot_rows;
mod snapshots;
mod spawn;
mod stalled;
mod start;
mod stop;
mod triage;
mod triage_close;
mod triage_list;
mod unblock;

#[cfg(test)]
mod add_tests;
#[cfg(test)]
mod annotation_tests;
#[cfg(test)]
mod brief_tests;
#[cfg(test)]
mod done_tests;
#[cfg(test)]
mod get_tests;
#[cfg(test)]
mod list_read_tests;
#[cfg(test)]
mod list_tests;
#[cfg(test)]
mod modify_tests;
#[cfg(test)]
mod next_tests;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod spawn_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod test_fixtures;

pub(super) use annotations::put_body;
pub(crate) use claim_state::live_claim_on;
pub(super) use done::MergeDone;
pub(crate) use holder::clock_owner;
pub use holder::SHELL_HOLDER;
pub use lease::lease_is_live;
pub use list::{DEFAULT_TASK_LIST_LIMIT, MAX_TASK_LIST_LIMIT};
pub(super) use note_text::opening_summary;
pub(crate) use note_text::{cut_chars, one_line};
pub(super) use refusal::{guard_rev, stale_rev};
pub(super) use snapshot_parts::SnapshotParts;
pub(super) use spawn::NextDates;
pub use stalled::{stalled_of, DEFAULT_STALLED_AFTER};
