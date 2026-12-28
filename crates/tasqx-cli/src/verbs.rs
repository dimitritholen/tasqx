//! The thin verb handlers: each `run_*` translates one clap command into one
//! JSON-API call and hands the (result, rendering) pair back to the Exit
//! terminal in `entry`. Thin is the property — anything that starts deciding
//! here instead of in core is a second dispatch path, which is the wrong
//! turn CLAUDE.md warns about.

mod add;
mod annotate;
mod bulk;
mod chart;
mod check;
mod echo;
mod editor;
mod export;
mod history;
mod import;
mod lifecycle;
mod links;
mod list;
mod memory;
mod memory_import;
mod memory_superseded;
mod memory_verify;
mod modify;
mod note;
mod project;
mod report;
mod show;
mod tokens;
mod triage;

pub(crate) use add::{run_add, Proposal};
pub(crate) use annotate::{run_annotate, run_unannotate};
pub(crate) use bulk::ask::How;
pub(crate) use bulk::choose::Found;
pub(crate) use bulk::pick::{is_task, tasks_in_front};
pub(crate) use bulk::suggest::is_filter;
pub(crate) use chart::run_chart;
pub(crate) use check::{run_check, run_git};
pub(crate) use echo::run_call;
pub(crate) use editor::write_new;
pub(crate) use export::{run_export, write_atomically};
pub(crate) use history::{run_history, run_redo, run_undo, run_undo_list};
pub(crate) use import::run_import;
pub(crate) use lifecycle::{
    claim_params, run_adjust, run_cancel, run_claim, run_claimed_ref, run_done, run_simple_ref,
    run_start,
};
pub(crate) use links::{run_dep, run_tag};
pub(crate) use list::{run_agenda, run_list, ListArgs};
pub(crate) use memory::run_memory;
pub(crate) use modify::{run_modify, ModifyArgs};
pub(crate) use note::{run_note, run_notes};
pub(crate) use project::run_init;
#[cfg(test)]
pub(crate) use report::report_params;
pub(crate) use report::{run_html_report, run_report, ReportArgs};
pub(crate) use show::{run_brief, run_next, run_show, run_why};
pub(crate) use tokens::run_tokens;
pub(crate) use triage::{run_triage, run_triage_inbox};
