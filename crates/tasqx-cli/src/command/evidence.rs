//! The verbs on what proves and costs a task: `check`, `git` and `tokens`.

use clap::{Args, Subcommand};

/// Acceptance criteria on a task (maps to check.add/set/remove).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("check"))]
pub(crate) struct Check {
    #[command(subcommand)]
    pub(crate) action: CheckAction,
}

/// D138. Three verbs under one noun, like `memory` and `theme`: a criterion is
/// added, marked and dropped, and a reader looking for any of those reaches for
/// the same word.
#[derive(Subcommand)]
pub(crate) enum CheckAction {
    /// Add an acceptance criterion to a task.
    Add {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The criterion, in your own words. May begin with `--`.
        body: Vec<String>,
    },
    /// Mark a criterion passed or failed, with the evidence for it.
    Set {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The check's id, from `tasqx show` — or its 1-based position there.
        check_id: String,
        /// open | passed | failed.
        #[arg(value_parser = tasqx_core::engine::CHECK_STATES)]
        state: String,
        /// Your proof: a test name, an excerpt of output, a commit sha.
        #[arg(long)]
        evidence: Option<String>,
    },
    /// Drop a criterion that was the wrong thing to ask.
    #[command(alias = "rm")]
    Remove {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The check's id — or its 1-based position in `tasqx show`.
        check_id: String,
    },
}

/// Record a PR event on the task its branch names (maps to git.event).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("git"))]
pub(crate) struct Git {
    #[command(subcommand)]
    pub(crate) action: GitAction,
}

/// D239. One verb under `git` today; the noun leaves room without a rename.
#[derive(Subcommand)]
pub(crate) enum GitAction {
    /// Report a PR event: opened starts the task, merged completes it when
    /// every check passed, closed adds a note. tasqx never asks GitHub.
    Event {
        /// opened | merged | closed.
        #[arg(value_parser = tasqx_core::engine::GIT_EVENTS)]
        event: String,
        /// The PR's branch; `task/<id>-<slug>` names the task.
        #[arg(long)]
        branch: String,
        /// The PR's URL.
        #[arg(long)]
        pr: Option<String>,
        /// The merge commit's sha.
        #[arg(long)]
        sha: Option<String>,
        /// The task, when the branch does not name it (short_id or UUID).
        #[arg(long, add = crate::complete::candidates::task_ids())]
        task: Option<String>,
    },
}

/// Token accounting maintenance.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("tokens"))]
pub(crate) struct Tokens {
    #[command(subcommand)]
    pub(crate) action: TokensAction,
}

#[derive(Subcommand)]
pub(crate) enum TokensAction {
    /// Record token spend on a task after the fact (maps to token.add), e.g. a
    /// count that arrived after the task was completed. Stored as a
    /// self-report at medium confidence. Give --total alone when
    /// only one number is known, or the split counts — never both.
    #[command(group(
        clap::ArgGroup::new("count")
            .required(true)
            .multiple(true)
            .args(["total", "input", "output", "cache_read", "cache_creation"])
    ))]
    Add {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// One unsplit count, kept apart from the four buckets.
        #[arg(long, value_name = "N", conflicts_with_all = ["input", "output", "cache_read", "cache_creation"])]
        total: Option<i64>,
        /// Input tokens.
        #[arg(long = "in", value_name = "N")]
        input: Option<i64>,
        /// Output tokens.
        #[arg(long = "out", value_name = "N")]
        output: Option<i64>,
        /// Cache-read tokens.
        #[arg(long, value_name = "N")]
        cache_read: Option<i64>,
        /// Cache-creation tokens.
        #[arg(long, value_name = "N")]
        cache_creation: Option<i64>,
        /// The AI tool that spent them, free-form. Default "unknown".
        #[arg(long, value_name = "TOOL", default_value = "unknown")]
        tool: String,
        /// The model that did the work.
        #[arg(long, value_name = "MODEL")]
        model: Option<String>,
        /// Replace what you reported on this task before, instead of adding to
        /// it: give the total of all you spent on it, not of the last turn.
        /// Measured counts and another holder's stay.
        #[arg(long)]
        correct: bool,
        /// Report as this holder, as in `claim --holder`. Default `user`, the shell.
        #[arg(long, value_name = "NAME")]
        holder: Option<String>,
    },
    /// Re-run log-parse attribution over stored history and locate transcripts for done tasks
    /// (maps to tokens.recompute): samples claimed by more than one task's window drop out,
    /// a task whose transcript is gone keeps its counts with confidence downgraded to low,
    /// and a done Claude Code task with no measured (log-parse or OTLP) row gets a HIGH
    /// measurement if its transcript is found. Dry-run by default: prints the per-task delta
    /// and writes nothing.
    Recompute {
        /// Actually write the repair. The dry-run default is not a convenience
        /// but the safety: this is the one verb in the API built to delete
        /// measurement rows, so destruction must be asked for by name.
        #[arg(long)]
        apply: bool,
    },
}
