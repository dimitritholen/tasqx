//! The subcommands of `check`, `git`, `note`, `tokens` and `chart`.

use clap::Subcommand;

use crate::command::parsers::{window_parser, MAX_CHART_DAYS, MAX_CHART_WEEKS};

#[derive(Subcommand)]
pub(crate) enum ChartKind {
    /// Tasks added vs done per ISO week (from the events table).
    Throughput {
        /// Filter DSL, e.g. "project:work" (default: the whole store). Same
        /// grammar `list`/`report`/`agenda` take (#663/D173): only the
        /// scoped tasks' events move a bar.
        // ponytail: this positional sits one `#[command(subcommand)]` level
        // below `Cli`, and `argv::prepass`'s dash-escaping only ever walks the
        // FIRST subcommand token, so a bare `-tag` exclusion here reaches clap
        // as an unrecognized flag instead of filter text (it errors loudly
        // rather than misreading, so nothing is silently wrong — just
        // untypable unquoted). `project:`/`+tag`/`status:` etc. are unaffected.
        // Upgrade path: teach `argv::subcommand_index`/`canonical_name` to
        // descend into a matched subcommand's own nested subcommands, the way
        // `list`/`agenda` already work at the top level.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
        /// Number of weeks to show (1-520; default 12).
        // Weekly is the only bucketing — the spec's `--weekly` flag was parsed
        // and dropped for two releases, so it is gone rather than documented.
        #[arg(long, allow_hyphen_values = true, value_parser = window_parser(MAX_CHART_WEEKS))]
        weeks: Option<usize>,
    },
    /// GitHub-style completion density per day (from done events).
    Heatmap {
        /// Filter DSL — see `throughput`'s.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
        /// Show a full year (52 weeks).
        #[arg(long)]
        year: bool,
        /// Number of weeks to show (1-520; default 12; overrides --year).
        #[arg(long, allow_hyphen_values = true, value_parser = window_parser(MAX_CHART_WEEKS))]
        weeks: Option<usize>,
    },
    /// Remaining open tasks over the last N days (reconstructed backwards
    /// from each task's current status, not read forwards off the events
    /// table — D59/D60).
    Burndown {
        /// Filter DSL, e.g. "project:work" (default: the whole store) — see
        /// `throughput`'s.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
        /// Restrict to a project (else all tasks). Shorthand for appending
        /// `project:<name>` (quoted) to `filter` above — kept for scripts
        /// and docs already spelling it this way; `project:work` on the
        /// positional says the same thing and composes with a second
        /// predicate the flag alone cannot (`chart burndown project:work
        /// +urgent`).
        // The archived-inclusive provider, unlike every other `--project`. This
        // is a READ and the engine really does chart an archived project, so the
        // narrow set would offer less than the command accepts; `add`, `modify`
        // and `use` all refuse an archived project outright, which is why they
        // take the narrow one. See `candidates::projects`.
        #[arg(long, add = crate::complete::candidates::projects_including_archived())]
        project: Option<String>,
        /// Number of days to show (1-3650; default 30).
        #[arg(long, allow_hyphen_values = true, value_parser = window_parser(MAX_CHART_DAYS))]
        days: Option<usize>,
    },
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

/// What `tasqx note <ID> …` does to a note. Typed after the id; the argv
/// pre-pass puts the subverb first for clap (see `argv::reorder_note`).
#[derive(Subcommand)]
pub(crate) enum NoteAction {
    /// Replace a note's text (maps to note.update).
    #[command(override_usage = "tasqx note <ID> edit <TEXT>...")]
    Edit {
        /// The note's short id or UUID.
        id: String,
        /// The new text, stored verbatim.
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Archive a note: out of `tasqx notes`, kept under `--archived` (maps to note.update).
    #[command(override_usage = "tasqx note <ID> archive")]
    Archive {
        /// The note's short id or UUID.
        id: String,
    },
    /// Bring an archived note back (maps to note.update).
    #[command(override_usage = "tasqx note <ID> unarchive")]
    Unarchive {
        /// The note's short id or UUID.
        id: String,
    },
    /// Delete a note for good (maps to note.remove); `tasqx undo` cannot bring it back.
    #[command(override_usage = "tasqx note <ID> rm")]
    Rm {
        /// The note's short id or UUID.
        id: String,
    },
    /// File a note as a task or a memory doc, and archive it (maps to note.promote).
    #[command(override_usage = "tasqx note <ID> promote <task|memory> [--title <TITLE>]")]
    Promote {
        /// The note's short id or UUID.
        id: String,
        /// What it becomes.
        #[arg(value_parser = ["task", "memory"])]
        to: String,
        /// The title. Omitted, the note's first line, cut at 80 characters.
        #[arg(long)]
        title: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum TokensAction {
    /// Record token spend on a task after the fact (maps to token.add), e.g. a
    /// count that arrived after the task was completed. Stored as a
    /// self-report at medium confidence (D50, D167). Give --total alone when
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
        /// One unsplit count, kept apart from the four buckets (D167).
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
