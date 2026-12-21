//! Command-line syntax declarations.
//!
//! This module owns clap parsing only. Execution, transport selection, and
//! rendering remain in the parent orchestration module.

mod actions;
mod machine;
mod memory;
mod parsers;
mod shared_args;

use clap::builder::PossibleValuesParser;
use clap::{Parser, Subcommand, ValueHint};

use crate::command::parsers::{priority_parser, window_parser, MAX_AGENDA_DAYS};
use crate::{CLEARABLE, VERSION};

pub(crate) use actions::{ChartKind, CheckAction, GitAction, NoteAction, TokensAction};
pub(crate) use machine::{ConfigAction, McpAction, SyncAction, ThemeAction};
pub(crate) use memory::MemoryAction;
pub(crate) use shared_args::{CorrelationArgs, SelfReportArgs};

#[derive(Parser)]
#[command(
    name = "tasqx",
    version = VERSION,
    // `-V` on a subcommand LISTED TASKS before this. Nothing was wrong at any
    // one layer: version was declared on the root only, so `-V` was not a flag
    // `list` knew, and the argv pre-pass then read it — correctly, by the dash
    // grammar — as the tag exclusion `-V`. But `-h` IS propagated by clap, so
    // the tool's two shortest conventions disagreed with each other.
    // Propagating declares `-V` everywhere, and `no_declared_short_flag_is_ever_escaped`
    // then exempts it from the pre-pass automatically, because that guard reads
    // clap's own arg table rather than a list of letters (D30).
    propagate_version = true,
    about = "The organiser for your AI: a backlog, a memory and a brief for your coding agent, and a fast, terminal-first task manager for you.",
    // #228.1: short aliases (`ls`, `d`, `rm`, `mod`, …) are deliberately
    // HIDDEN from clap — `visible_alias` was tried and reverted, because
    // hidden is what lets `tasqx mod<TAB>` complete to the canonical `modify`
    // rather than to `mod` itself (`aliases_complete_when_no_canonical_name_claims_the_prefix`
    // in `tests/completion/command_tree.rs` pins that behaviour, and it is a real feature:
    // a bare `tasqx <TAB>` stays a readable list of ~20 verbs instead of the
    // ~35 the alias set would add). The one place they ARE all listed is
    // `tasqx manual`'s COMMANDS table, which this line now says outright
    // instead of leaving a reader who checks `--help` first to guess that
    // `ls`/`d`/`rm`/… exist at all.
    after_help = "Run `tasqx manual` for the full in-terminal guide (COMMANDS lists every short alias), or `tasqx <command> -h` for examples.",
    disable_help_subcommand = true
)]
pub(super) struct Cli {
    /// Print the raw JSON API result instead of the human table.
    #[arg(long, global = true)]
    pub(super) json: bool,

    /// Theme name (built-in slate|slate-light|nord|gruvbox|dracula|solarized|mono, or a user file).
    /// Overrides $TASQX_THEME and the config file (DESIGN.md §8).
    #[arg(long, global = true)]
    pub(super) theme: Option<String>,

    /// Local socket / named-pipe address of a tasqx daemon. Overrides $TASQX_SOCK.
    /// When a daemon is reachable, one-shot commands route through it (single
    /// writer); otherwise they run in-process. A set $TASQX_DB naming a
    /// different store than that daemon's is refused. Also selects the address for
    /// `daemon` and `watch`.
    #[arg(long, global = true)]
    pub(super) socket: Option<String>,

    /// Never route through a daemon; always run one-shot in-process (the
    /// pre-daemon behaviour). Escape hatch for scripts.
    #[arg(long, global = true)]
    pub(super) no_daemon: bool,

    #[command(subcommand)]
    pub(super) command: Option<Command>,
}

/// [`Cli::command()`] with every subcommand's `-V` display name flattened
/// back to `tasqx` (#228.7), and `tasqx` as the name in every usage line, which
/// clap otherwise reads off `argv[0]`: `tasqx.exe` on Windows.
///
/// clap's `propagate_version` gives every subcommand its own `-V`/`--version`
/// flag, which is what lets `tasqx list -V` work at all — but the string it
/// prints comes from `Command::_build_subcommand`, which manufactures a
/// display name by joining the parent chain with hyphens
/// (`Command::display_name`'s doc calls this the "canonical" name, the same
/// shape cargo subcommands use). For a single-binary tool with one version,
/// `tasqx-list 0.6.0` looks like a second binary that does not exist, and a
/// nested one like `tasqx chart throughput -V` would read `tasqx-chart-throughput`.
/// There is one version everywhere, so every position should print the one
/// name the binary actually has. `Command::display_name` only takes effect
/// when it is `None` at build time, so this must run before parsing, not
/// after.
pub(super) fn cli_command() -> clap::Command {
    use clap::CommandFactory;
    let mut cmd = Cli::command().bin_name("tasqx");
    flatten_display_names(&mut cmd, "tasqx");
    cmd
}

fn flatten_display_names(cmd: &mut clap::Command, name: &str) {
    let owned = std::mem::replace(cmd, clap::Command::new(""));
    *cmd = owned.display_name(name.to_string());
    for sub in cmd.get_subcommands_mut() {
        flatten_display_names(sub, name);
    }
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Create a project (maps to project.create).
    #[command(after_help = crate::docs::cmddoc::after_help("init"))]
    Init {
        /// Project name, e.g. work.tasqx
        name: String,
        /// Optional description.
        #[arg(long)]
        desc: Option<String>,
    },
    /// Add a task (maps to task.add). Supports inline +tag / project: / !prio sugar.
    #[command(alias = "a", alias = "new", after_help = crate::docs::cmddoc::after_help("add"))]
    Add {
        /// The task title (may carry inline sugar).
        // The sugar prefix dispatcher: `+`, `project:`, `!` and the value keys.
        // Both positionals whose words reach `sugar::parse_add` carry this, and
        // `complete::candidates::tests::every_sugar_positional_offers_sugar`
        // reads clap's arg table and `sugar::SUGAR_POSITIONALS` to fail the
        // build for one that does not. A line comment rather than a doc one:
        // clap renders doc comments into `--help`, and where the candidates come
        // from is not something a user reading help needs.
        #[arg(add = crate::complete::candidates::sugar_words())]
        title: Vec<String>,
        /// File the task under an existing project (see `tasqx projects`).
        #[arg(long, add = crate::complete::candidates::projects())]
        project: Option<String>,
        /// Priority: H, M, or L (or high/medium/low).
        #[arg(long, short, value_parser = priority_parser(), ignore_case = true)]
        priority: Option<String>,
        /// Due date — natural language ok (e.g. friday, "in 3 days", eom, -1d).
        // `allow_hyphen_values` for the same reason as `--remind` below: a
        // signed offset (`--due -1d`, capturing something already overdue) is a
        // leading-hyphen value, and clap reads those as unknown flags.
        #[arg(long, allow_hyphen_values = true)]
        due: Option<String>,
        /// Scheduled date — natural language ok.
        #[arg(long, allow_hyphen_values = true)]
        scheduled: Option<String>,
        /// Wait-until date — natural language ok (task stays in backlog).
        #[arg(long, allow_hyphen_values = true)]
        wait: Option<String>,
        /// Recurrence rule, e.g. "every 3 days" or "weekly on mon,wed,fri".
        #[arg(long)]
        repeat: Option<String>,
        /// Reminder: a due-anchored offset (-1h, -30m, -2d) or an absolute date
        /// ("friday 9am"). Without this, the task never notifies (§9).
        // `allow_hyphen_values` is required, not cosmetic: the common form
        // starts with `-`, and clap would otherwise read `--remind -1h` as an
        // unknown `-1` flag and reject the command.
        #[arg(long, allow_hyphen_values = true)]
        remind: Option<String>,
        /// Effort estimate — human duration (4h, 90m, 1h30m, 2d) or ISO PT4H.
        #[arg(long, short = 'e')]
        estimate: Option<String>,
        /// Token budget — a size gauge over FRESH tokens (input + output +
        /// cache creation; cache reads are not counted). It stops nothing:
        /// tasqx is a store an agent calls between turns and cannot preempt
        /// one. An overrun is a signal that the task was probably too big to
        /// hand over whole.
        #[arg(long, value_name = "N")]
        budget_tokens: Option<i64>,
        /// Repeatable tag flag.
        // `value_name` is what brings this into
        // `every_tag_valued_arg_offers_tag_names`'s scope; the derive would
        // otherwise render `<TAGS>` off the plural field name and the guard
        // would silently not cover it.
        #[arg(
            long = "tag",
            short = 't',
            value_name = "TAG",
            add = crate::complete::candidates::tags()
        )]
        tags: Vec<String>,
        /// File it in triage: a proposal kept out of `@working` until
        /// `tasqx accept` (D238).
        #[arg(long)]
        triage: bool,
        /// The task this was found while working on; links the two with
        /// `derived_from` (D238).
        #[arg(long, value_name = "ID", add = crate::complete::candidates::task_ids())]
        discovered_from: Option<String>,
    },
    /// Change a task (maps to task.modify). Takes the same inline sugar and
    /// natural-language dates as `add`; clear a field with `--clear <field>`.
    ///
    /// Setting and clearing are deliberately different shapes (DESIGN.md §12-D13):
    /// a value is `due:friday` / `--due friday`, and removal is only ever
    /// `--clear due`. There is no magic empty value — `--due ""` is a bad date,
    /// not an erasure, so a shell that expands a variable to nothing can never
    /// silently wipe a field it meant to set.
    #[command(alias = "mod", alias = "m", alias = "edit", after_help = crate::docs::cmddoc::after_help("modify"))]
    Modify {
        /// short_id or UUID.
        // Every positional in this tree that takes a task reference carries
        // this, and `complete::candidates::tests::every_task_id_positional_offers_ids`
        // reads clap's own arg table to fail the build for one that does not.
        // A line comment rather than a doc one: clap renders doc comments into
        // `--help`, and where the candidates come from is not something a user
        // reading help needs. The reasoning — why the title travels with the id,
        // why one provider serves `done` and `reopen` alike — is in
        // `candidates::task_ids`.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// New title words and/or inline sugar (due:friday, +tag, project:p,
        /// !high, est:4h, repeat:"every week", remind:-1h). Bare words become the
        /// new title; omit them to leave the title alone.
        // The same dispatcher `add`'s title carries, for the same reason: this
        // is the other half of `sugar::SUGAR_POSITIONALS`.
        #[arg(add = crate::complete::candidates::sugar_words())]
        rest: Vec<String>,
        /// Move the task to an existing project (see `tasqx projects`).
        #[arg(long, add = crate::complete::candidates::projects())]
        project: Option<String>,
        /// Priority: H, M, or L (or high/medium/low).
        #[arg(long, short, value_parser = priority_parser(), ignore_case = true)]
        priority: Option<String>,
        /// Due date — natural language ok (friday, "in 3 days", eom, -1d).
        #[arg(long, allow_hyphen_values = true)]
        due: Option<String>,
        /// Scheduled date — natural language ok.
        #[arg(long, allow_hyphen_values = true)]
        scheduled: Option<String>,
        /// Wait-until date — natural language ok.
        #[arg(long, allow_hyphen_values = true)]
        wait: Option<String>,
        /// Recurrence rule, e.g. "every 3 days" or "weekly on mon,wed,fri".
        /// Clear it with `--clear recurrence`.
        #[arg(long)]
        repeat: Option<String>,
        /// Reminder: a due-anchored offset (-1h, -30m) or an absolute date.
        // `allow_hyphen_values` here for the same reason as on `add`: the common
        // value starts with `-` and clap would read it as an unknown flag.
        #[arg(long, allow_hyphen_values = true)]
        remind: Option<String>,
        /// Effort estimate — human duration (4h, 90m, 1h30m, 2d) or ISO PT4H.
        #[arg(long, short = 'e')]
        estimate: Option<String>,
        /// Correct the tracked-time total — human duration (4h, 90m, 1h30m,
        /// 2d) or ISO PT4H. Overwrites the stored total outright rather than
        /// adding to it; clear it back to zero with `--clear tracked`.
        #[arg(long)]
        tracked: Option<String>,
        /// Token budget — a size gauge over FRESH tokens (input + output +
        /// cache creation; cache reads are not counted). It stops nothing:
        /// tasqx is a store an agent calls between turns and cannot preempt
        /// one. An overrun is a signal that the task was probably too big to
        /// hand over whole.
        #[arg(long, value_name = "N")]
        budget_tokens: Option<i64>,
        /// Add a tag (repeatable). Routed to tag.add.
        #[arg(
            long = "tag",
            short = 't',
            value_name = "TAG",
            add = crate::complete::candidates::tags()
        )]
        tags: Vec<String>,
        /// Clear a field back to unset (repeatable). The only removal syntax for
        /// a steering field; a tag comes off with `tasqx untag <ref> <tag>`.
        #[arg(
            long = "clear",
            value_name = "FIELD",
            value_parser = CLEARABLE,
        )]
        clear: Vec<String>,
        /// Optimistic concurrency: fail with `conflict` (exit 5) unless the task
        /// is still at this rev, so a concurrent edit is reported instead of
        /// clobbered. `tasqx show <ref> --json` reports the current `_rev`, and
        /// every successful modify prints the new one.
        #[arg(long, value_name = "REV")]
        expected_rev: Option<i64>,
        /// Act as this claim holder, for a task claimed with `claim --holder` (D236).
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
        /// Override another holder's live claim; the event records whose (D236).
        #[arg(long)]
        force_claim: bool,
    },
    /// List tasks (maps to task.list). Bare `tasqx` shows the working set.
    #[command(alias = "ls", alias = "l", after_help = crate::docs::cmddoc::after_help("list"))]
    List {
        /// Filter DSL, e.g. "project:work status:pending +api".
        // Deliberately NOT `allow_hyphen_values`, unlike `--due`/`--remind`.
        // `-tag` is core filter grammar and must be typable, but the setting
        // buys that by making this positional swallow every later hyphen
        // token INCLUDING clap's own flags, which broke `list @working
        // --json`. The dash is hidden by the `argv` pre-pass instead, leaving
        // clap full authority over every `--flag` in any position.
        //
        // `filter_words()` and not a bare `ArgValueCompleter`: the pre-pass
        // above escapes into this very positional, so a completer that does not
        // restore the dash is handed `\u{1}ne` where the user typed `-ne` and
        // answers nothing for every tag exclusion. `complete::escaping_drift`
        // fails the build for one, and requires this attachment to exist —
        // membership comes from `argv::FILTER_COMMANDS`, so a filter command
        // added tomorrow is a red build until it is completed too.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
        /// Sort key(s), e.g. `due` or `-due` for descending (repeatable, or
        /// comma-separated). Maps straight onto `task.list`'s own `sort` param
        /// — see `tasqx docs` for the valid names. Default: `-urgency`,
        /// unchanged from before this flag existed.
        ///
        /// `allow_hyphen_values`, unlike the filter positional above: a sort
        /// key's OWN grammar puts the descending marker on the value
        /// (`--sort -due`), so clap must not mistake it for another flag.
        /// Left unvalidated here on purpose — the engine already refuses an
        /// unknown key naming every valid one (`bad_request`), and repeating
        /// that list in a second parser is exactly the copy this codebase
        /// keeps paying for (D30).
        #[arg(long, allow_hyphen_values = true, value_delimiter = ',')]
        sort: Vec<String>,
        /// Cap the number of rows returned. Maps to `task.list`'s `limit`.
        /// Defaults to 100 when omitted, and is clamped to 10,000 even when
        /// given explicitly.
        #[arg(long)]
        limit: Option<u64>,
        /// Skip this many matching rows before `--limit` is applied. Maps to
        /// `task.list`'s `offset`.
        #[arg(long)]
        offset: Option<u64>,
        /// Return only these task fields (repeatable, or comma-separated) —
        /// see `tasqx docs` for the valid names. Maps to `task.list`'s
        /// `fields`; an unknown name is refused by the engine, same as above.
        #[arg(long, value_delimiter = ',')]
        fields: Vec<String>,
        /// Choose work as this holder: with `@working` (the default), tasks anyone else
        /// has claimed are left out (D236). Without it the list is a view and shows them.
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
    },
    /// What is coming up, when (maps to task.list). `list` ordered by time and
    /// grouped by day, instead of by urgency.
    ///
    /// A task is placed on the EARLIER of its `due` and `scheduled` — the first
    /// day it asks anything of you — and the `WHEN` column says which of the two
    /// that was. A task carrying neither is not on any day, so it is not in the
    /// table; it is counted, and the footer names `tasqx list` as the view that
    /// shows it. Rows past the horizon are counted the same way. Those are the
    /// only two reasons this view holds a row back — done and cancelled work is
    /// not among them, because it never matched the filter to begin with (see
    /// the notes below), so there is no count for it here.
    ///
    /// Overdue rows are always shown, whatever `--days` says. A horizon is a
    /// question about the future, and an agenda that hid what you are already
    /// late on would be answering a different one.
    #[command(alias = "ag", alias = "cal", after_help = crate::docs::cmddoc::after_help("agenda"))]
    Agenda {
        /// Filter DSL, e.g. "project:work +api" (default: the working set).
        // Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
        // `List::filter` for why the pre-pass and not `allow_hyphen_values`.
        // Being named `filter` is what puts this positional under
        // `argv::tests::every_filter_positional_is_registered`, which fails the
        // build unless `agenda` is in `FILTER_COMMANDS` too.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
        /// How many days ahead to look (1-3650; default 14). Overdue tasks are
        /// shown regardless.
        //
        // A `--days N` flag rather than the `agenda week` / `agenda month`
        // keyword the spec sketched. The keyword form buys a closed vocabulary
        // that then has to be completed, documented and translated into a
        // number anyway, and it cannot express "the next three days" — which is
        // the window a Wednesday afternoon actually wants. One number covers
        // every case the keywords would have, and the footer already reports the
        // exact `--days` that would reach whatever the horizon cut.
        #[arg(long, allow_hyphen_values = true, value_parser = window_parser(MAX_AGENDA_DAYS))]
        days: Option<usize>,
    },
    /// Start a task timer (maps to task.start).
    #[command(alias = "s", after_help = crate::docs::cmddoc::after_help("start"))]
    Start {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Keep other active tasks running (opt out of single-active).
        #[arg(long)]
        keep: bool,
        /// Start as this claim holder, to start a task claimed with `claim --holder`.
        /// The clock itself stays anonymous, as a shell's always was (D236).
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
        #[command(flatten)]
        correlation: CorrelationArgs,
    },
    /// Stop the task timer (maps to task.stop).
    #[command(alias = "st", after_help = crate::docs::cmddoc::after_help("stop"))]
    Stop {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Act as this claim holder, for a task claimed with `claim --holder` (D236).
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
        /// Override another holder's live claim; the event records whose (D236).
        #[arg(long)]
        force_claim: bool,
    },
    /// Claim a task so other agents skip it (maps to task.claim).
    ///
    /// D236: a lease, default 30m and at most 24h. Claiming again renews it;
    /// an expired lease is anyone's. While it is live, another holder's
    /// `start` is refused and the task leaves their `next` and `@working`.
    #[command(after_help = crate::docs::cmddoc::after_help("claim"))]
    Claim {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// How long the lease runs: 30m, 2h (estimate's grammar). Default 30m, at most 24h.
        #[arg(long, value_name = "DURATION")]
        lease: Option<String>,
        /// Who holds it. Default `user`, the shell; an agent's own id otherwise.
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
    },
    /// Give a claim up (maps to task.release).
    ///
    /// D236: only the holder releases. `done` and `cancel` release it too.
    #[command(after_help = crate::docs::cmddoc::after_help("release"))]
    Release {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The holder giving it up. Default `user`, the shell.
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
        /// Release a claim someone else holds, e.g. one a dead session left behind.
        #[arg(long)]
        force_claim: bool,
    },
    /// Correct a task's tracked time by a signed duration (maps to task.adjust_tracked).
    #[command(after_help = crate::docs::cmddoc::after_help("adjust"))]
    Adjust {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Signed duration: -2h25m takes time off, +30m (or 30m) adds it.
        #[arg(allow_hyphen_values = true)]
        delta: String,
        /// Why the time is being corrected (required; kept in the event log).
        #[arg(long)]
        reason: String,
    },
    /// Complete a task (maps to task.done).
    #[command(alias = "d", alias = "x", alias = "complete", after_help = crate::docs::cmddoc::after_help("done"))]
    Done {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Complete the task even though some of its dependencies are still
        /// open (recorded; `report --outcomes` counts it under FORCED).
        #[arg(long)]
        force: bool,
        /// The claim holder completing it, for a task claimed with `claim --holder` (D236).
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
        /// Override another holder's live claim; the event records whose (D236).
        #[arg(long)]
        force_claim: bool,
        #[command(flatten)]
        correlation: CorrelationArgs,
        #[command(flatten)]
        self_report: SelfReportArgs,
    },
    /// Show a task's full detail incl. tags/annotations/deps (maps to task.get).
    #[command(alias = "get", after_help = crate::docs::cmddoc::after_help("show"))]
    Show {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Print the task as a 72-column box-drawn card, for pasting into a document.
        #[arg(long)]
        card: bool,
        /// With --card: draw the borders with + - | instead of box-drawing characters.
        #[arg(long, requires = "card")]
        ascii: bool,
    },
    /// Everything needed before starting a task, in one read (maps to task.brief).
    #[command(after_help = crate::docs::cmddoc::after_help("brief"))]
    Brief {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// How many memory hits to show.
        #[arg(long, value_name = "N")]
        memory_limit: Option<u64>,
        /// Print the task as a 72-column box-drawn card, for pasting into a document.
        #[arg(long)]
        card: bool,
        /// With --card: draw the borders with + - | instead of box-drawing characters.
        #[arg(long, requires = "card")]
        ascii: bool,
    },
    /// Acceptance criteria on a task (maps to check.add/set/remove).
    #[command(after_help = crate::docs::cmddoc::after_help("check"))]
    Check {
        #[command(subcommand)]
        action: CheckAction,
    },
    /// Record a PR event on the task its branch names (maps to git.event).
    #[command(after_help = crate::docs::cmddoc::after_help("git"))]
    Git {
        #[command(subcommand)]
        action: GitAction,
    },
    /// Cancel a task (maps to task.cancel).
    #[command(
        alias = "delete",
        alias = "del",
        alias = "rm",
        after_help = crate::docs::cmddoc::after_help("cancel")
    )]
    Cancel {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The claim holder cancelling it, for a task claimed with `claim --holder` (D236).
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
        /// Cancel it although another holder has a live claim on it (D236).
        #[arg(long)]
        force_claim: bool,
    },
    /// The triage inbox, oldest first: proposals waiting to be accepted,
    /// declined or marked a duplicate, with the tool that filed each and the
    /// task it was found on (D238).
    #[command(after_help = crate::docs::cmddoc::after_help("triage"))]
    Triage,
    /// Accept a task in triage: it becomes pending (maps to task.triage).
    #[command(after_help = crate::docs::cmddoc::after_help("accept"))]
    Accept {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
    },
    /// Decline a task in triage: it is cancelled, the reason kept as a note
    /// (maps to task.triage).
    #[command(after_help = crate::docs::cmddoc::after_help("decline"))]
    Decline {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Why it was declined; stored as a note on the task.
        #[arg(long)]
        reason: Option<String>,
        /// The claim holder acting, for a task claimed with `claim --holder` (D236).
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
        /// Act although another holder has a live claim on it (D236).
        #[arg(long)]
        force_claim: bool,
    },
    /// Mark a task in triage a duplicate of another: it is cancelled, its
    /// notes move to the original and the two are linked (maps to task.triage).
    #[command(after_help = crate::docs::cmddoc::after_help("duplicate"))]
    Duplicate {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The task it repeats.
        #[arg(long, value_name = "ID", add = crate::complete::candidates::task_ids())]
        of: String,
        /// The claim holder acting, for a task claimed with `claim --holder` (D236).
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
        /// Act although another holder has a live claim on it (D236).
        #[arg(long)]
        force_claim: bool,
    },
    /// Reopen a done/cancelled task (maps to task.reopen).
    #[command(after_help = crate::docs::cmddoc::after_help("reopen"))]
    Reopen {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
    },
    /// Undo the last thing this store recorded (maps to event.revert).
    ///
    /// Deliberately argument-free. The core undoes the NEWEST event and nothing
    /// else, because that is the only position from which its inverses are exact
    /// rather than plausible (see `engine/undo.rs`); a `<ref>` here would look
    /// like a courtesy and would silently reach past whatever happened
    /// elsewhere. Twelve operations are undoable and every other one refuses by
    /// name, saying what does take it back.
    #[command(alias = "u", after_help = crate::docs::cmddoc::after_help("undo"))]
    Undo,
    /// Show one task's recorded events, newest first (maps to event.list).
    #[command(after_help = crate::docs::cmddoc::after_help("history"))]
    History {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// How many events to show, newest first (default 50). Maps to
        /// `event.list`'s `limit`.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        limit: Option<u64>,
    },
    /// Annotate a task (maps to annotation.add), correct one note in place
    /// with `--edit <annotation>` (maps to annotation.update, D165), or move it
    /// to another task with `--move <annotation> --to <task>` (maps to
    /// annotation.move, D211). A note is named by its full id, a unique prefix
    /// of 8+ characters, or the `[n]` position `tasqx show` prints.
    #[command(after_help = crate::docs::cmddoc::after_help("annotate"))]
    Annotate {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Replace the body of this annotation instead of adding one; its id,
        /// timestamp and position are kept.
        #[arg(long, value_name = "ANNOTATION")]
        edit: Option<String>,
        /// Move this annotation to the task named by `--to` instead of adding
        /// one; its id, text and timestamp are kept (maps to annotation.move,
        /// D211).
        #[arg(
            long = "move",
            value_name = "ANNOTATION",
            requires = "to",
            conflicts_with_all = ["edit", "text"]
        )]
        move_: Option<String>,
        /// The task `--move` sends the annotation to: short_id or UUID.
        #[arg(long, value_name = "TASK", requires = "move_", add = crate::complete::candidates::task_ids())]
        to: Option<String>,
        /// The annotation text; `-`, or nothing on a pipe, reads it from
        /// stdin; nothing on a terminal opens $VISUAL/$EDITOR.
        text: Vec<String>,
    },
    /// Permanently scrub one annotation's text by id (maps to
    /// annotation.remove).
    ///
    /// A hard delete (D113): the body is overwritten in the store, not merely
    /// hidden, so a secret pasted into a note is actually gone. `tasqx undo`
    /// does not cover this — there is nothing left to restore.
    #[command(after_help = crate::docs::cmddoc::after_help("unannotate"))]
    Unannotate {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The annotation: its full id, a unique prefix of 8+ characters, or the
        /// `[n]` position `tasqx show <ref>` prints.
        annotation_id: String,
    },
    /// Attach one or more tags to a task (maps to tag.add).
    ///
    /// The same operation `tasqx modify <ref> +tag` performs, spelled as its own
    /// verb so the sugar is not the only way in — and so `untag` has a sibling
    /// with the same argument shape.
    #[command(after_help = crate::docs::cmddoc::after_help("tag"))]
    Tag {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Tag names, with or without the leading `+`.
        //
        // `value_name = "TAG"` is load-bearing, not cosmetic: it is what puts
        // this positional inside `every_tag_valued_arg_offers_tag_names`. The
        // derive would otherwise render `<TAGS>` off the plural field name and
        // the guard would silently not cover it.
        #[arg(
            value_name = "TAG",
            required = true,
            add = crate::complete::candidates::tags()
        )]
        tags: Vec<String>,
    },
    /// Remove one or more tags from a task (maps to tag.remove).
    ///
    /// A tag the task does not carry is exit 4, not a quiet success — see the
    /// `tag.remove` docs in the engine for why this differs from `undep`.
    #[command(after_help = crate::docs::cmddoc::after_help("untag"))]
    Untag {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Tag names, with or without the leading `+`.
        //
        // See `Tag::tags`: the `value_name` is what the tag-completion guard
        // keys on.
        #[arg(
            value_name = "TAG",
            required = true,
            add = crate::complete::candidates::tags()
        )]
        tags: Vec<String>,
    },
    /// Add a dependency: <ref> depends on <depends_on> (maps to dependency.add).
    #[command(after_help = crate::docs::cmddoc::after_help("dep"))]
    Dep {
        /// The dependent task (short_id or UUID).
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The task it depends on (short_id or UUID).
        #[arg(add = crate::complete::candidates::task_ids())]
        depends_on: String,
    },
    /// Remove a dependency (maps to dependency.remove).
    #[command(after_help = crate::docs::cmddoc::after_help("undep"))]
    Undep {
        /// The dependent task (short_id or UUID).
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// The task it depended on (short_id or UUID).
        #[arg(add = crate::complete::candidates::task_ids())]
        depends_on: String,
    },
    /// Set the default project — where a bare `tasqx add` lands (maps to
    /// project.use).
    ///
    /// The project must already exist (`tasqx init <name>`) and must not be
    /// archived. `tasqx projects` marks the current default with `*`.
    #[command(after_help = crate::docs::cmddoc::after_help("use"))]
    Use {
        /// An existing, non-archived project name.
        //
        // `value_name` is what makes this reachable by
        // `every_project_valued_arg_offers_project_names`: the guard decides
        // membership by the name the argument ANNOUNCES for its value, exactly
        // as `every_path_shaped_arg_declares_how_to_complete_it` does for
        // PATH/FILE/DIR, rather than by a list of verbs kept in a test. Without
        // it this positional would announce `<NAME>` and drop out of the guard's
        // scope while still very much taking a project name.
        //
        // `init` deliberately stays `<NAME>`: it CREATES a project, so the
        // existing ones are precisely the names it will refuse.
        #[arg(value_name = "PROJECT", add = crate::complete::candidates::projects())]
        name: String,
    },
    /// Retire a project — out of rotation, tasks untouched (maps to
    /// project.archive).
    ///
    /// D22: an archived project drops out of `tasqx projects` (`--all` still
    /// shows it) and no verb may name it — including this one, so archiving a
    /// project that is already archived is a `conflict` (exit 5) rather than a
    /// second success that changed nothing. (`store.import` restores the flag
    /// from a document and is the one write that still names one.) Archiving
    /// the project that IS the default clears the default in the same
    /// transaction, and the printed line says so — where a bare `tasqx add`
    /// lands is the fact this verb is most able to change silently.
    #[command(after_help = crate::docs::cmddoc::after_help("archive"))]
    Archive {
        /// An existing project name.
        //
        // `value_name = "PROJECT"` for the same reason as `Use::name`: it is
        // what puts this positional inside
        // `every_project_valued_arg_offers_project_names`, which decides
        // membership by the name an argument announces for its value rather
        // than by a list of verbs kept in a test. The candidates deliberately
        // exclude archived projects — see `candidates::projects`, where the
        // reason for THIS site is written down, and where the carve-out this
        // site used to need is recorded as retired.
        #[arg(value_name = "PROJECT", add = crate::complete::candidates::projects())]
        name: String,
    },
    /// Put an archived project back into rotation (maps to project.unarchive).
    ///
    /// D215: the mirror of `archive`. The project's tasks never left; this puts
    /// the project back among the ones `use`, `add` and `next` take. A project
    /// that is not archived is a `conflict` (exit 5). It does not re-point the
    /// default project an archive may have cleared; `tasqx use` does.
    #[command(after_help = crate::docs::cmddoc::after_help("unarchive"))]
    Unarchive {
        /// An archived project name.
        //
        // Offers archived projects too: they are exactly what this takes.
        #[arg(value_name = "PROJECT", add = crate::complete::candidates::projects_including_archived())]
        name: String,
    },
    /// List projects (maps to project.list).
    #[command(after_help = crate::docs::cmddoc::after_help("projects"))]
    Projects {
        /// Include archived projects.
        #[arg(long)]
        all: bool,
    },
    /// Grouped summary report (maps to report.summary), or a self-contained
    /// HTML review with `--html` (DESIGN.md §8).
    #[command(after_help = crate::docs::cmddoc::after_help("report"))]
    Report {
        /// Optional group_by (project|status|priority) then optional filter DSL.
        // Hyphen-tolerant because the tail is filter DSL and `-tag` is part of
        // it — via the `argv` pre-pass, not `allow_hyphen_values`, which would
        // swallow `--html`; see `List::filter`.
        //
        // `report_words()` and not `filter_words()`: this is the one filter
        // positional whose FIRST word may be something else, and `report_params`
        // is where that is decided. Offering only filter tokens would leave the
        // three axes — a closed vocabulary the tool knows exactly — unoffered at
        // the position they are legal in.
        #[arg(add = crate::complete::candidates::report_words())]
        args: Vec<String>,
        /// Emit a single self-contained HTML report (inline CSS + SVG, no
        /// external requests) instead of the terminal table.
        #[arg(long)]
        html: bool,
        /// Write the HTML report to this file (default: stdout). Requires --html.
        ///
        /// `requires` because only the `--html` branch of `execute` ever reads
        /// it: the terminal-table branch destructures it away with `..`, so
        /// `report --out r.html` used to print the table, write no file, and
        /// exit 0. Under a CI redirect that reads as a report that was written.
        /// Same silent omission `--all` below is guarded against.
        #[arg(
            long,
            value_name = "PATH",
            value_hint = ValueHint::FilePath,
            requires = "html"
        )]
        out: Option<String>,
        /// Count cancelled tasks too. By default a report excludes cancelled
        /// tasks, unless the filter itself names a status (DESIGN D24).
        ///
        /// With `--html` it puts cancelled tasks in the page's search index
        /// (D212); the outcomes section counts cancellations either way, and
        /// the band, standup, grid and chart keep D24's exclusion.
        #[arg(long)]
        all: bool,
        /// Window `tracked_total`/the token buckets to work done or spend
        /// measured at or after this instant, instead of each task's lifetime
        /// total — same date grammar as `--due` (D97).
        ///
        /// A different axis from `completed.after:` in the filter DSL above:
        /// that selects tasks by completion date, this bounds WHEN the tracked
        /// time or token measurement itself landed, regardless of whether or
        /// when its task completed.
        ///
        /// With `--html` the pair is the page's period instead (D212): the
        /// band, the grid and the outcomes count what happened in it, against
        /// the same span before it. Default: the 7 days ending today.
        ///
        /// `allow_hyphen_values` for the same reason as `--due` above: a
        /// signed relative offset (`--since -7d`) is a leading-hyphen value.
        #[arg(long, value_name = "WHEN", allow_hyphen_values = true)]
        since: Option<String>,
        /// The other end of `--since`'s window: excludes anything at or after
        /// this instant.
        #[arg(long, value_name = "WHEN", allow_hyphen_values = true)]
        until: Option<String>,
        /// Show the four token buckets (cache read/write, in, out) as their
        /// own columns instead of the single largest-bucket cell (#212,
        /// D48a) — comma-separated, from the same vocabulary
        /// `report.summary`'s `metrics` param accepts. Naming a non-token
        /// metric here is accepted but has no effect: COUNT/EST/OVERDUE/
        /// TRACKED already always show, and this flag only changes the
        /// TOKENS display.
        ///
        /// Refused alongside `--html` (D212): the page has no columns to
        /// choose, and a flag it accepted and ignored is the silent no-op
        /// `--out` above is guarded against.
        #[arg(
            long,
            value_delimiter = ',',
            value_parser = tasqx_core::engine::SUMMARY_METRICS,
            conflicts_with = "html"
        )]
        metrics: Option<Vec<String>>,
        /// Report outcomes instead of counts (D137): rework, estimate
        /// calibration, cost, silent completions and abandoned work, over the
        /// tasks that CLOSED.
        ///
        /// A second method under one verb rather than a verb of its own,
        /// because a reader asking "how is this going" reaches for `report`
        /// either way — the same shape `--html` already has.
        ///
        /// With `--html` it names a section the page always carries (D212),
        /// so it is accepted and changes nothing there. Rejected alongside
        /// `--all`: that is D24's cancelled-work escape hatch, which
        /// `report.outcomes` has no use for — there a cancellation is a
        /// measured outcome, not noise.
        #[arg(long, conflicts_with_all = ["all", "metrics"])]
        outcomes: bool,
        /// Embed annotation bodies in the HTML page (newest three per task),
        /// behind a toggle. Off by default (D212): the page is a file meant
        /// to be shared, and bodies are where client detail lives.
        #[arg(long, requires = "html")]
        with_notes: bool,
    },
    /// Native terminal charts from the event log (DESIGN.md §8).
    #[command(after_help = crate::docs::cmddoc::after_help("chart"))]
    Chart {
        /// Which chart; bare `chart` draws `throughput`.
        #[command(subcommand)]
        kind: Option<ChartKind>,
    },
    /// Theme tools: list built-ins or preview a theme's roles (DESIGN.md §8).
    #[command(after_help = crate::docs::cmddoc::after_help("theme"))]
    Theme {
        #[command(subcommand)]
        action: ThemeAction,
    },
    /// Read and change tasqx settings (DESIGN.md §12-D25).
    #[command(after_help = crate::docs::cmddoc::after_help("config"))]
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Capture a quick note: an idea, a URL to read later (maps to note.add,
    /// D241). Not a task: no urgency, no `@working`, no report.
    ///
    /// `tasqx note <ID>` prints one note whole; `tasqx note <ID> <SUBVERB>`
    /// changes it. The subverb follows the id, so a note may open with any
    /// word, `edit` included.
    #[command(
        override_usage = "tasqx note <TEXT>... [--project <PROJECT>]\n       tasqx note <ID> [edit <TEXT>... | archive | unarchive | rm | promote <task|memory>]",
        args_conflicts_with_subcommands = true,
        subcommand_negates_reqs = true,
        after_help = crate::docs::cmddoc::after_help("note")
    )]
    Note {
        #[command(subcommand)]
        action: Option<NoteAction>,
        /// The note's text, stored verbatim; several words are joined by spaces.
        #[arg(required = true)]
        text: Vec<String>,
        /// File it under this project. Omitted, the note has none.
        #[arg(long, add = crate::complete::candidates::projects())]
        project: Option<String>,
    },
    /// List notes, newest first (maps to note.list, D241).
    #[command(after_help = crate::docs::cmddoc::after_help("notes"))]
    Notes {
        /// Only notes holding an http:// or https:// link.
        #[arg(long)]
        links: bool,
        /// Archived notes instead of open ones.
        #[arg(long, conflicts_with = "all")]
        archived: bool,
        /// Open and archived notes.
        #[arg(long)]
        all: bool,
        /// Only notes whose text contains this, ignoring case.
        #[arg(long, value_name = "TEXT")]
        search: Option<String>,
        /// Only notes filed under this project.
        #[arg(long, add = crate::complete::candidates::projects())]
        project: Option<String>,
    },
    /// Memory: store and search knowledge docs + annotations (DESIGN.md §12-D41).
    #[command(after_help = crate::docs::cmddoc::after_help("memory"))]
    Memory {
        #[command(subcommand)]
        action: MemoryAction,
    },
    /// Token accounting maintenance (DESIGN.md §12-D50).
    #[command(after_help = crate::docs::cmddoc::after_help("tokens"))]
    Tokens {
        #[command(subcommand)]
        action: TokensAction,
    },
    /// Export tasks as canonical JSON (maps to store.export).
    #[command(after_help = crate::docs::cmddoc::after_help("export"))]
    Export {
        /// Optional filter DSL.
        // Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
        // `List::filter`.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
        /// Widen a filtered export's docs/projects to ones that carry no
        /// project (D171). Refused on an unfiltered export — there is
        /// nothing to widen from.
        #[arg(long)]
        include_unscoped: bool,
        /// Write the document to this file instead of stdout. The file is
        /// replaced whole (written beside it, then renamed over it), so an
        /// interrupted export never leaves half a backup.
        #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
        out: Option<String>,
    },
    /// Import tasks from a file, or `-` for stdin (maps to store.import).
    #[command(after_help = crate::docs::cmddoc::after_help("import"))]
    Import {
        /// Path to a canonical JSON document (`{tasks, projects,
        /// default_project, docs}`, as `tasqx export` writes) or a bare array
        /// of tasks, or `-` for stdin.
        // A line comment, not a doc one: clap renders doc comments into
        // `--help`, and why a hint was chosen is not something a user reading
        // help needs. `FilePath` even though `-` is also accepted — a shell
        // offering the stdin sentinel would be noise, and a user who wants it
        // types one character.
        #[arg(value_hint = ValueHint::FilePath)]
        file: String,
        /// Run the import and roll it back (D184): report every renumbering,
        /// merge and refusal against this store without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Merge a task this store already holds instead of replacing it
        /// (D185): union its notes, checks, tags and edges, take each field
        /// from the side whose event last wrote it, and count tracked time
        /// from both stores' histories together (D189).
        #[arg(long)]
        merge: bool,
    },
    /// Sync this store with its remote: pull, merge, push (D201).
    ///
    /// Pulls every snapshot the remote holds, merges each into this store the
    /// way `import --merge` does, and pushes the result back, retrying from
    /// the pull when another machine pushed in between. The remote is a
    /// connector, `tasqx-remote-<name>` on PATH, chosen by `sync setup`.
    #[command(
        after_help = crate::docs::cmddoc::after_help("sync"),
        args_conflicts_with_subcommands = true
    )]
    Sync {
        #[command(subcommand)]
        action: Option<SyncAction>,
        /// Print the connector, the last version synced and when, and sync nothing.
        #[arg(long)]
        status: bool,
    },
    /// Print the single highest-urgency unblocked task (the "what now" button).
    #[command(after_help = crate::docs::cmddoc::after_help("next"))]
    Next {
        /// Filter DSL, ANDed with `@working` (default: `@working` alone).
        ///
        /// Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
        /// `List::filter`. Unlike `list`/`pick`, a caller's filter never
        /// REPLACES `@working` — it narrows it — so `tasqx next project:x`
        /// still skips blocked and backlog tasks in that project rather than
        /// widening to every status the way `tasqx list project:x` does.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
        /// Print the task as a 72-column box-drawn card, for pasting into a document.
        #[arg(long)]
        card: bool,
        /// With --card: draw the borders with + - | instead of box-drawing characters.
        #[arg(long, requires = "card")]
        ascii: bool,
        /// Choose as this holder: a task anyone else has claimed is never picked
        /// (D236). Default `user`, the shell.
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
    },
    /// Open the dashboard: an overview screen over the working set, deadlines,
    /// blocked work, projects, burndown and token spend (DESIGN.md §12-D58).
    ///
    /// The same screen a bare `tasqx` opens on a terminal, spelled explicitly —
    /// so it works when the bare invocation is switched off, and so scripts can
    /// ask for the panels as data with `--json`.
    ///
    /// Needs a terminal of at least 56x14, and says so rather than drawing a
    /// half screen. `--json` needs neither: it opens nothing.
    #[command(alias = "dash", after_help = crate::docs::cmddoc::after_help("dashboard"))]
    Dashboard {
        /// Which panels `--json` answers with, comma-separated
        /// (now,next,due,blocked,recent,projects,burndown,tokens). Narrows
        /// `dashboard.panels` for this call only, and only on the `--json`
        /// path — the interactive screen still reads `dashboard.panels` from
        /// config (#152).
        #[arg(long, value_name = "LIST")]
        panels: Option<String>,
    },
    /// Browse tasks on a full-screen list, and start one (maps to task.list,
    /// task.get, then task.start).
    ///
    /// Each row is the row `tasqx list` prints. j/k or the arrows move, enter
    /// opens the task's `tasqx show` card (esc goes back), and `s` starts the
    /// task under the cursor. `/` searches: a fuzzy subsequence match over id,
    /// title, project and tags, whitespace splitting it into terms that all
    /// have to match; enter or esc keeps the filter, and esc in the list clears
    /// it and then leaves.
    ///
    /// `s` is the only key with a side effect, and it has one: this verb starts
    /// the task it selects. Leaving without starting one exits 0 — a browser
    /// you close is not a failed run — while a filter that matches no task
    /// exits 4, having started nothing either way. Under `--json` the body's
    /// `started` says whether this call actually opened a timer: false when you
    /// left, and false on a task that was already running, which `start`
    /// answers idempotently.
    ///
    /// It needs a real terminal on BOTH stdin and stdout, so it refuses in a
    /// pipe rather than writing escape codes into it (exit 2, D26).
    #[command(alias = "p", alias = "fzf", after_help = crate::docs::cmddoc::after_help("pick"))]
    Pick {
        /// Filter DSL, e.g. "project:work +api" (default: the working set).
        ///
        /// Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
        /// `List::filter` for why the pre-pass and not `allow_hyphen_values`.
        /// Being named `filter` is what puts this positional under
        /// `argv::tests::every_filter_positional_is_registered`, which fails
        /// the build unless `pick` is in `FILTER_COMMANDS` too — and, since
        /// that guard reads only the escaping half, under
        /// `every_filter_command_gets_its_dashes_back`, which is what makes
        /// the sentence above true rather than intended. It was intended and
        /// not true when this verb shipped: `pick` was registered for escaping
        /// and missing from [`Command::filter_tail_mut`], so `tasqx pick -api`
        /// filtered on `"\u{1}api"`.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
        /// Choose as this holder: a task anyone else has claimed is not offered,
        /// and `s` starts as this holder (D236). Default `user`, the shell.
        #[arg(long, value_name = "ID")]
        holder: Option<String>,
    },
    /// Launch your agent CLI (claude or codex) bound to a task (maps to
    /// task.brief, task.claim, task.start, then task.stop and task.release).
    ///
    /// tasqx runs the official binary on PATH as a child on this terminal and
    /// waits for it (D245). Before it starts, the task is claimed and its timer
    /// started; the agent gets the task's brief, its acceptance checks and the
    /// project's standing rulings as start context, and TASQX_WORK_TASK,
    /// TASQX_WORK_SESSION and TASQX_WORK_CONTEXT in its environment, with
    /// TASQX_DB (and TASQX_SOCK, through a daemon) naming the store this
    /// command used. When it
    /// exits, the timer stops and the claim is released, and its exit code is
    /// this command's.
    ///
    /// Without a ref, the `pick` browser opens over the working set (less
    /// tasks someone has claimed or that are running) with the cursor on what
    /// `tasqx next` would answer; enter launches. Without
    /// --agent, the remembered `work.agent` is used, else the one agent on
    /// PATH, else one question among them whose answer is remembered. Off a
    /// terminal nothing is asked: a missing ref or agent is refused with exit
    /// 2, naming what to pass. Leaving a question writes nothing.
    #[command(after_help = crate::docs::cmddoc::after_help("work"))]
    Work {
        /// short_id or UUID. Omitted, choose one in the `pick` browser.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: Option<String>,
        /// The agent CLI to launch, this time.
        #[arg(long, value_parser = PossibleValuesParser::new(crate::work::AGENTS))]
        agent: Option<String>,
    },
    /// The hook command `tasqx work` registers with the agent (no API call).
    ///
    /// The agent runs it on its session events with the event's JSON on
    /// stdin (D248, D256). It acts only inside the `tasqx work` session it was
    /// registered for, named by TASQX_WORK_TASK and TASQX_WORK_SESSION (for
    /// codex, TASQX_WORK_SESSIONS), and never breaks the agent: anything it
    /// cannot do is a line on stderr, and it exits 0. You do not run it
    /// yourself.
    #[command(after_help = crate::docs::cmddoc::after_help("hook"))]
    Hook {
        /// The agent whose hook this is.
        #[arg(value_parser = PossibleValuesParser::new(crate::work::AGENTS))]
        agent: String,
    },
    /// Explain a task's urgency breakdown (maps to task.get + the D1 formula).
    #[command(after_help = crate::docs::cmddoc::after_help("why"))]
    Why {
        /// short_id or UUID.
        #[arg(add = crate::complete::candidates::task_ids())]
        r#ref: String,
        /// Print the task as a 72-column box-drawn card, for pasting into a document.
        #[arg(long)]
        card: bool,
        /// With --card: draw the borders with + - | instead of box-drawing characters.
        #[arg(long, requires = "card")]
        ascii: bool,
    },
    /// stdio one-shot: read ONE JSON request envelope on stdin, write ONE response.
    #[command(after_help = crate::docs::cmddoc::after_help("api"))]
    Api,
    /// Run the long-lived daemon: bind a local socket / named pipe and serve the
    /// JSON API to many concurrent clients, pushing live change notifications
    /// (DESIGN.md §2). Ctrl-C stops it cleanly.
    #[command(after_help = crate::docs::cmddoc::after_help("daemon"))]
    Daemon {
        /// Store path for the daemon's single Engine (default: $TASQX_DB or the
        /// platform data dir). The socket address comes from the global
        /// `--socket` / $TASQX_SOCK / the platform default.
        #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
        db: Option<String>,
    },
    /// Live view: connect to a daemon, subscribe, and re-render the working set
    /// on every `task.changed` push (DESIGN.md §6a). Needs a running daemon.
    #[command(after_help = crate::docs::cmddoc::after_help("watch"))]
    Watch {
        /// Filter DSL (default: the working set).
        // Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
        // `List::filter`.
        #[arg(add = crate::complete::candidates::filter_words())]
        filter: Vec<String>,
    },
    /// Open a live kanban of your tasks in the browser; drag a card to change it.
    ///
    /// Serves one self-contained page on 127.0.0.1 behind a secret token, and
    /// updates it from the daemon's pushes. Needs a running daemon. A drag
    /// starts, stops, completes, reopens or cancels a task, or sets its
    /// priority; `--scope read` serves the same board with every write refused.
    #[command(after_help = crate::docs::cmddoc::after_help("board"))]
    Board {
        /// Port to bind on 127.0.0.1 (default: `board.port`, else a free one).
        #[arg(long, value_name = "PORT", value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
        /// Print the URL but do not launch a browser.
        #[arg(long)]
        no_open: bool,
        /// `write` lets a drag change tasks; `read` refuses every write
        /// server-side (a wall screen or a standup display).
        #[arg(long, default_value = "write", value_parser = ["read", "write"])]
        scope: String,
    },
    /// Bundled MCP server (DESIGN.md §7, §12-D7).
    #[command(after_help = crate::docs::cmddoc::after_help("mcp"))]
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
    /// Open the English user guide in your browser: one self-contained HTML file
    /// (inline CSS + JS, no external requests), generated from this binary.
    ///
    /// Needs no store and no network. The file IS the deliverable and opening it
    /// is a courtesy, so a missing browser is never an error — the launch is
    /// attempted, a failure is reported on stderr with the path, and the command
    /// exits 0. That keeps `docs` headless/CI-safe by default rather than by flag.
    #[command(after_help = crate::docs::cmddoc::after_help("docs"))]
    Docs {
        /// Write the guide to this path instead of a temp file. Implies --no-open:
        /// naming an output file is asking for the file, not for a browser.
        // Excludes --stdout: `run_docs` returns on the stdout branch before it
        // ever looks at `out`, so the pair wrote no file and exited 0. Two
        // destinations for one document is a usage error — which is what the
        // manual's `[--out PATH | --no-open | --stdout]` already promised.
        #[arg(
            long,
            value_name = "PATH",
            value_hint = ValueHint::FilePath,
            conflicts_with = "stdout"
        )]
        out: Option<String>,
        /// Write the file but never launch a browser. Prints the path instead.
        #[arg(long)]
        no_open: bool,
        /// Write the HTML to stdout instead of a file (pipe it anywhere).
        #[arg(long)]
        stdout: bool,
        /// Write ONE captured screen as a standalone page — the terminal
        /// styling of the guide, nothing else — to --out, or to stdout. An
        /// unknown name exits 2 listing the screens there are.
        // Excludes --no-open: nothing here opens a browser, and a flag that
        // suppresses something that never happens reads as if it did.
        // `--stdout` stays compatible: it is what this already does without
        // `--out`, so spelling it changes nothing.
        #[arg(long, value_name = "NAME", conflicts_with = "no_open")]
        screen: Option<String>,
    },
    /// Who made tasqx, where to find it, and what build this is.
    /// Prints the author, two links, this build's version and commit, and the
    /// store it would open. Needs no store and no network.
    #[command(after_help = crate::docs::cmddoc::after_help("about"))]
    About {
        /// Print the third-party notices instead: the attribution and licence
        /// texts of the embedding model compiled into this binary (D196).
        #[arg(long)]
        notices: bool,
    },

    /// Browse the complete manual in your terminal: a themed, navigable guide.
    /// `tasqx manual` prints the table of contents; `tasqx manual <command|topic>`
    /// opens that page, or both where a name is a command and a topic
    /// (`projects`, `daemon`). Needs no store and no network.
    #[command(alias = "man", after_help = crate::docs::cmddoc::after_help("manual"))]
    Manual {
        /// A command (e.g. `init`), an alias, or a topic slug (e.g. `filters`).
        topic: Option<String>,
    },
    /// Print the line that turns on Tab completion for tasqx.
    ///
    /// It writes one line to stdout, so `tasqx completions bash >> ~/.bashrc`
    /// works.
    #[command(after_help = crate::docs::cmddoc::after_help("completions"))]
    Completions {
        /// Which shell (bash, elvish, fish, powershell, zsh). Detected from
        /// $SHELL when omitted; on Windows nothing sets $SHELL, so name it.
        // Not a `value_parser` over the five names: `pwsh` and `/usr/bin/zsh`
        // must resolve through clap's own alias set, the way `$TASQX_COMPLETE`
        // does (`complete::activation::resolve_shell`).
        #[arg(add = crate::complete::activation::shells())]
        shell: Option<String>,
    },
    /// Install the Claude Code, Codex and Gemini integrations: the MCP server and the bundled skills.
    ///
    /// On a terminal it opens a checklist of what is installed: tick what you
    /// want and press enter. Piped, or with `--list`, it prints that list. The
    /// skills are compiled into this binary, and the MCP server is registered
    /// through each tool's own `mcp add`. Needs no store.
    #[command(after_help = crate::docs::cmddoc::after_help("setup"))]
    Setup {
        /// Print each item and its status, then exit.
        #[arg(long)]
        list: bool,
        /// Install every item that is not installed, without the screen.
        #[arg(long, conflicts_with = "list")]
        yes: bool,
        /// With --yes, also replace a skill file that differs from the bundled one.
        #[arg(long, requires = "yes")]
        force: bool,
        /// Only this item (mcp, tasqx-workflow, retro, codex:mcp, gemini:tasqx-workflow, ...); repeat for more.
        #[arg(long, value_name = "NAME")]
        only: Vec<String>,
        /// Treat DIR as the home directory, the one holding `.claude`, `.codex` and `.gemini`.
        #[arg(long, value_name = "DIR", value_hint = ValueHint::DirPath)]
        home: Option<std::path::PathBuf>,
    },
}

impl Command {
    /// The positional tail that is filter DSL, for the ONE caller that has to
    /// put [`crate::argv`]'s hidden dashes back.
    ///
    /// This exists as a method rather than as a `match` inline in `run()`
    /// because the two halves of the escape pair were, until #51's review, two
    /// independent hand-maintained lists: `argv::FILTER_COMMANDS` decided which
    /// commands get their `-tag` tokens escaped, and a match arm in `run()`
    /// decided which get them restored. `pick` was added to the first and not
    /// the second, so every `tasqx pick -api` built the filter string
    /// `"\u{1}api"` — C7's exact shape, the sentinel surviving into a value the
    /// user then sees, one surface further along than the `--theme -nord` leak
    /// that named it. Nothing failed, because the guard on that pair
    /// (`argv::tests::every_filter_positional_is_registered`) only ever read
    /// the FILTER_COMMANDS half.
    ///
    /// One list is still a list, but it is now a list a test can drive: the
    /// guard `every_filter_command_gets_its_dashes_back` parses `-needs` for
    /// every name in `FILTER_COMMANDS` through the real pre-pass and the real
    /// restore, and fails naming the command whose tail still carries a
    /// sentinel. A command added to `FILTER_COMMANDS` alone now fails the
    /// build instead of shipping a filter nobody can type.
    pub(super) fn filter_tail_mut(&mut self) -> Option<&mut Vec<String>> {
        match self {
            Command::List { filter, .. }
            | Command::Export { filter, .. }
            | Command::Watch { filter }
            | Command::Pick { filter, .. }
            | Command::Next { filter, .. }
            // `..` because `agenda` carries `--days` beside its tail; the dash
            // restoration is about the tail and nothing else.
            | Command::Agenda { filter, .. } => Some(filter),
            // `report`'s tail is spelled `args`: it carries an optional
            // group_by word before the filter DSL, and the escape applies to
            // the whole tail either way.
            Command::Report { args, .. } => Some(args),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
