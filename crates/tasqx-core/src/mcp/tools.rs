//! The §7 tool surface, one `const fn` per tool, grouped by area.
//!
//! [`super::listing::TOOL_SPECS`] lists these calls in `tools/list` order; that order
//! is what a client sees, so a new tool is a fn here AND a line there. Each fn
//! is `const` so the table stays a plain `static` built at compile time, its
//! schemas still `LazyLock`s that render on first read (#43).

mod annotations;
mod checks;
mod dependencies;
mod memory_reads;
mod memory_writes;
mod notes;
mod projects;
mod reports;
mod task_outcomes;
mod task_reads;
mod task_writes;
mod time_and_claims;

pub(super) use annotations::{
    annotate_task, move_annotation, remove_annotation, update_annotation,
};
pub(super) use checks::{add_check, remove_check, set_check};
pub(super) use dependencies::{add_dependency, remove_dependency};
pub(super) use memory_reads::{get_memory, list_memory, search_memory};
pub(super) use memory_writes::{add_memory, remove_memory, update_memory};
pub(super) use notes::{add_note, get_note, list_notes, promote_note, remove_note, update_note};
pub(super) use projects::{create_project, list_projects};
pub(super) use reports::{outcomes, summary};
pub(super) use task_outcomes::{cancel_task, complete_task, reopen_task, triage_task};
pub(super) use task_reads::{brief_task, get_task, list_tasks, next};
pub(super) use task_writes::{add_task, modify_task, tag_task, untag_task};
pub(super) use time_and_claims::{
    add_tokens, adjust_tracked, claim_task, release_task, start_timer, stop_timer,
};
