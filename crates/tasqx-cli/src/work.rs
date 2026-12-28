//! `tasqx work` (D245): launch the user's own agent CLI bound to a task.
//!
//! tasqx holds no AI and no credentials here. It runs the official `claude`
//! or `codex` binary found on PATH as a child on this terminal, with the
//! task's start context passed the way each CLI documents, and waits. Every
//! question comes first and writes nothing; the claim and the timer are taken
//! right before the spawn and given back after it, whatever the child did.

use serde_json::json;

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{config, note_after_output, tui, CmdOutcome};

mod agent_args;
mod agent_choice;
mod agent_question;
mod codex_done;
mod codex_sessions;
mod command_line;
mod env;
mod hook;
mod hook_hint;
mod launch;
mod questions;
mod run_files;
mod store_calls;
mod task_choice;

pub use agent_choice::AGENTS;
pub(crate) use codex_done::codex_done_correlation;
pub(crate) use hook::run_hook;
pub(crate) use questions::refusal;

use agent_choice::{installed, setting};
use agent_question::ask_agent;
use launch::launch;
use questions::{decide, AgentQuestion, Target};
use task_choice::choose_task;
pub(crate) use task_choice::work_candidates;

/// `tasqx work [REF] [--agent claude|codex]`.
pub(crate) fn run_work(
    be: &mut Backend,
    ctx: &Ctx,
    r: Option<String>,
    flag: Option<String>,
) -> CmdOutcome {
    let remembered = config::toml_value(None, setting());
    let decided = decide(
        be,
        r,
        AgentQuestion {
            flag: flag.as_deref(),
            remembered: remembered.as_deref(),
            installed: &installed(),
            interactive: tui::is_interactive(&ctx.caps),
        },
        |be| choose_task(be, ctx),
        ask_agent,
    )?;
    launch_decided(be, decided, |be, target, agent| {
        launch(be, ctx, target, agent)
    })
}

/// Hand what [`decide`] settled to `launch`, once, or to nothing at all when
/// the reader left a question.
fn launch_decided(
    be: &mut Backend,
    decided: Option<(Target, &'static str, bool)>,
    launch: impl FnOnce(&mut Backend, &Target, &'static str) -> CmdOutcome,
) -> CmdOutcome {
    let Some((target, agent, remember)) = decided else {
        return cancelled();
    };
    if remember {
        if let Err(e) = config::write_value(None, setting(), agent) {
            note_after_output(format!("note: could not remember the agent: {}", e.message));
        }
    }
    launch(be, &target, agent)
}

/// Leaving a question: exit 0, nothing written, nothing printed.
fn cancelled() -> CmdOutcome {
    Ok((json!({ "launched": false }), String::new()))
}
