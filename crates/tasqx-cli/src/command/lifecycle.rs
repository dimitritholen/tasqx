//! The verbs that move a task: its clock, its claim and its end, and `undo`.

use clap::Args;

use crate::command::shared_args::{CorrelationArgs, SelfReportArgs};

/// Start a task timer (maps to task.start).
#[derive(Args)]
#[command(alias = "s", after_help = crate::docs::cmddoc::after_help("start"))]
pub(crate) struct Start {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Keep other active tasks running (opt out of single-active).
    #[arg(long)]
    pub(crate) keep: bool,
    /// Start as this claim holder, to start a task claimed with `claim --holder`.
    /// The clock itself stays anonymous, as a shell's always was.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
    #[command(flatten)]
    pub(crate) correlation: CorrelationArgs,
}

/// Stop the task timer (maps to task.stop).
#[derive(Args)]
#[command(alias = "st", after_help = crate::docs::cmddoc::after_help("stop"))]
pub(crate) struct Stop {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Act as this claim holder, for a task claimed with `claim --holder`.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
    /// Override another holder's live claim; the event records whose.
    #[arg(long)]
    pub(crate) force_claim: bool,
}

/// Claim a task so other agents skip it (maps to task.claim).
///
/// A claim is a lease, default 30m and at most 24h. Claiming again renews it;
/// an expired lease is anyone's. While it is live, another holder's
/// `start` is refused and the task leaves their `next` and `@working`.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("claim"))]
pub(crate) struct Claim {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// How long the lease runs: 30m, 2h (estimate's grammar). Default 30m, at most 24h.
    #[arg(long, value_name = "DURATION")]
    pub(crate) lease: Option<String>,
    /// Who holds it. Default `user`, the shell; an agent's own id otherwise.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
}

/// Give a claim up (maps to task.release).
///
/// Only the holder releases. `done` and `cancel` release it too.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("release"))]
pub(crate) struct Release {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// The holder giving it up. Default `user`, the shell.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
    /// Release a claim someone else holds, e.g. one a dead session left behind.
    #[arg(long)]
    pub(crate) force_claim: bool,
}

/// Correct a task's tracked time by a signed duration (maps to task.adjust_tracked).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("adjust"))]
pub(crate) struct Adjust {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Signed duration: -2h25m takes time off, +30m (or 30m) adds it.
    #[arg(allow_hyphen_values = true)]
    pub(crate) delta: String,
    /// Why the time is being corrected (required; kept in the event log).
    #[arg(long)]
    pub(crate) reason: String,
}

/// Complete one or more tasks (maps to task.done; several to task.bulk).
#[derive(Args)]
#[command(alias = "d", alias = "x", alias = "complete", after_help = crate::docs::cmddoc::after_help("done"))]
pub(crate) struct Done {
    /// short_id or UUID; several as `1 3`, a range as `3-6`, or a filter as in
    /// `tasqx list`. A range and a filter ask first.
    #[arg(required = true, add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: Vec<String>,
    /// Complete the task even though some of its dependencies are still
    /// open (recorded; `report --outcomes` counts it under FORCED).
    #[arg(long)]
    pub(crate) force: bool,
    /// The claim holder completing it, for a task claimed with `claim --holder`.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
    /// Override another holder's live claim; the event records whose.
    #[arg(long)]
    pub(crate) force_claim: bool,
    /// Change the tasks of a filter or a range without the question.
    #[arg(long)]
    pub(crate) yes: bool,
    #[command(flatten)]
    pub(crate) correlation: CorrelationArgs,
    #[command(flatten)]
    pub(crate) self_report: SelfReportArgs,
}

/// Cancel one or more tasks (maps to task.cancel; several to task.bulk).
#[derive(Args)]
#[command(
    alias = "delete",
    alias = "del",
    alias = "rm",
    after_help = crate::docs::cmddoc::after_help("cancel")
)]
pub(crate) struct Cancel {
    /// short_id or UUID; several as `1 3`, a range as `3-6`, or a filter as in
    /// `tasqx list`. A range and a filter ask first.
    #[arg(required = true, add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: Vec<String>,
    /// The claim holder cancelling it, for a task claimed with `claim --holder`.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
    /// Cancel it although another holder has a live claim on it.
    #[arg(long)]
    pub(crate) force_claim: bool,
    /// Change the tasks of a filter or a range without the question.
    #[arg(long)]
    pub(crate) yes: bool,
}

/// Reopen a done/cancelled task (maps to task.reopen).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("reopen"))]
pub(crate) struct Reopen {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
}

/// Undo your last step, and the one before it when you run it again (maps to
/// event.revert).
///
/// A step is everything one command changed. It goes back as a whole, and only
/// while no later step changed the same. Fifteen operations are undoable and
/// every other one refuses by name, saying what does take it back.
#[derive(Args)]
#[command(alias = "u", after_help = crate::docs::cmddoc::after_help("undo"))]
pub(crate) struct Undo {
    /// The step to undo, by its number in `--list`; your last one without it.
    #[arg(conflicts_with = "list")]
    pub(crate) step: Option<i64>,
    /// Show the last steps and whether each can be undone; undo nothing.
    /// Maps to event.steps.
    #[arg(long)]
    pub(crate) list: bool,
    /// How many steps to show, newest first (default 20). Maps to
    /// `event.steps`' `limit`.
    #[arg(long, requires = "list", value_parser = clap::value_parser!(u64).range(1..))]
    pub(crate) limit: Option<u64>,
}
