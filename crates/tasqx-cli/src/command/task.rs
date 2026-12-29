//! The verbs that write a task's own fields: `add` and `modify`.

use clap::Args;

use crate::command::parsers::priority_parser;
use crate::CLEARABLE;

/// Add a task (maps to task.add). Supports inline +tag / project: / !prio sugar.
#[derive(Args)]
#[command(alias = "a", alias = "new", after_help = crate::docs::cmddoc::after_help("add"))]
pub(crate) struct Add {
    /// The task title (may carry inline sugar).
    // The sugar prefix dispatcher: `+`, `project:`, `!` and the value keys.
    // Both positionals whose words reach `sugar::parse_add` carry this, and
    // `complete::candidates::tests::every_sugar_positional_offers_sugar`
    // reads clap's arg table and `sugar::SUGAR_POSITIONALS` to fail the
    // build for one that does not. A line comment rather than a doc one:
    // clap renders doc comments into `--help`, and where the candidates come
    // from is not something a user reading help needs.
    #[arg(add = crate::complete::candidates::sugar_words())]
    pub(crate) title: Vec<String>,
    /// File the task under an existing project (see `tasqx projects`).
    #[arg(long, add = crate::complete::candidates::projects())]
    pub(crate) project: Option<String>,
    /// Priority: H, M, or L (or high/medium/low).
    #[arg(long, short, value_parser = priority_parser(), ignore_case = true)]
    pub(crate) priority: Option<String>,
    /// Due date — natural language ok (e.g. friday, "in 3 days", eom, -1d).
    // `allow_hyphen_values` for the same reason as `--remind` below: a
    // signed offset (`--due -1d`, capturing something already overdue) is a
    // leading-hyphen value, and clap reads those as unknown flags.
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) due: Option<String>,
    /// Scheduled date — natural language ok.
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) scheduled: Option<String>,
    /// Wait-until date — natural language ok (task stays in backlog).
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) wait: Option<String>,
    /// Recurrence rule, e.g. "every 3 days" or "every mon,wed,fri".
    #[arg(long)]
    pub(crate) repeat: Option<String>,
    /// Reminder: a due-anchored offset (-1h, -30m, -2d) or an absolute date
    /// ("friday 9am"). Without this, the task never notifies.
    // `allow_hyphen_values` is required, not cosmetic: the common form
    // starts with `-`, and clap would otherwise read `--remind -1h` as an
    // unknown `-1` flag and reject the command.
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) remind: Option<String>,
    /// Effort estimate — human duration (4h, 90m, 1h30m, 2d) or ISO PT4H.
    #[arg(long, short = 'e')]
    pub(crate) estimate: Option<String>,
    /// Token budget — a size gauge over FRESH tokens (input + output +
    /// cache creation; cache reads are not counted). It stops nothing:
    /// tasqx is a store an agent calls between turns and cannot preempt
    /// one. An overrun is a signal that the task was probably too big to
    /// hand over whole.
    #[arg(long, value_name = "N")]
    pub(crate) budget_tokens: Option<i64>,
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
    pub(crate) tags: Vec<String>,
    /// File it in triage: a proposal kept out of `@working` until
    /// `tasqx accept`.
    #[arg(long)]
    pub(crate) triage: bool,
    /// The task this was found while working on; links the two with
    /// `derived_from`.
    #[arg(long, value_name = "ID", add = crate::complete::candidates::task_ids())]
    pub(crate) discovered_from: Option<String>,
}

/// Change one or more tasks (maps to task.modify; several to task.bulk). Takes the same inline sugar and
/// natural-language dates as `add`; clear a field with `--clear <field>`.
///
/// Setting and clearing are deliberately different shapes:
/// a value is `due:friday` / `--due friday`, and removal is only ever
/// `--clear due`. There is no magic empty value — `--due ""` is a bad date,
/// not an erasure, so a shell that expands a variable to nothing can never
/// silently wipe a field it meant to set.
#[derive(Args)]
#[command(alias = "mod", alias = "m", alias = "edit", after_help = crate::docs::cmddoc::after_help("modify"))]
pub(crate) struct Modify {
    /// short_id or UUID, a range as `3-6`, or a filter as in `tasqx list`. A
    /// range and a filter ask first.
    // Every positional in this tree that takes a task reference carries
    // this, and `complete::candidates::tests::every_task_id_positional_offers_ids`
    // reads clap's own arg table to fail the build for one that does not.
    // A line comment rather than a doc one: clap renders doc comments into
    // `--help`, and where the candidates come from is not something a user
    // reading help needs. The reasoning — why the title travels with the id,
    // why one provider serves `done` and `reopen` alike — is in
    // `candidates::task_ids`.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// New title words and/or inline sugar (due:friday, +tag, project:p,
    /// !high, est:4h, repeat:"every week", remind:-1h). Bare words become the
    /// new title; omit them to leave the title alone. Numbers right after the
    /// first are more tasks, and then the change is made with flags.
    // The same dispatcher `add`'s title carries, for the same reason: this
    // is the other half of `sugar::SUGAR_POSITIONALS`.
    #[arg(add = crate::complete::candidates::sugar_words())]
    pub(crate) rest: Vec<String>,
    // How many of `rest` follow the first task with no flag between. Clap puts
    // all of them in one list, so `command::from_matches` counts them.
    #[arg(skip)]
    pub(crate) together: usize,
    /// Move the task to an existing project (see `tasqx projects`).
    #[arg(long, add = crate::complete::candidates::projects())]
    pub(crate) project: Option<String>,
    /// Priority: H, M, or L (or high/medium/low).
    #[arg(long, short, value_parser = priority_parser(), ignore_case = true)]
    pub(crate) priority: Option<String>,
    /// Due date — natural language ok (friday, "in 3 days", eom, -1d).
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) due: Option<String>,
    /// Move the due date from where it is, by days, weeks, months or years: 3d,
    /// 1w, -2mo, 1y. Each task moves from its own date.
    #[arg(long, value_name = "OFFSET", allow_hyphen_values = true)]
    pub(crate) move_due: Option<String>,
    /// Scheduled date — natural language ok.
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) scheduled: Option<String>,
    /// Wait-until date — natural language ok.
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) wait: Option<String>,
    /// Recurrence rule, e.g. "every 3 days" or "every mon,wed,fri".
    /// Clear it with `--clear recurrence`.
    #[arg(long)]
    pub(crate) repeat: Option<String>,
    /// Reminder: a due-anchored offset (-1h, -30m) or an absolute date.
    // `allow_hyphen_values` here for the same reason as on `add`: the common
    // value starts with `-` and clap would read it as an unknown flag.
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) remind: Option<String>,
    /// Effort estimate — human duration (4h, 90m, 1h30m, 2d) or ISO PT4H.
    #[arg(long, short = 'e')]
    pub(crate) estimate: Option<String>,
    /// Correct the tracked-time total — human duration (4h, 90m, 1h30m,
    /// 2d) or ISO PT4H. Overwrites the stored total outright rather than
    /// adding to it; clear it back to zero with `--clear tracked`.
    #[arg(long)]
    pub(crate) tracked: Option<String>,
    /// Token budget — a size gauge over FRESH tokens (input + output +
    /// cache creation; cache reads are not counted). It stops nothing:
    /// tasqx is a store an agent calls between turns and cannot preempt
    /// one. An overrun is a signal that the task was probably too big to
    /// hand over whole.
    #[arg(long, value_name = "N")]
    pub(crate) budget_tokens: Option<i64>,
    /// Add a tag (repeatable). Routed to tag.add.
    #[arg(
        long = "tag",
        short = 't',
        value_name = "TAG",
        add = crate::complete::candidates::tags()
    )]
    pub(crate) tags: Vec<String>,
    /// Clear a field back to unset (repeatable). The only removal syntax for
    /// a steering field; a tag comes off with `tasqx untag <ref> <tag>`.
    #[arg(
        long = "clear",
        value_name = "FIELD",
        value_parser = CLEARABLE,
    )]
    pub(crate) clear: Vec<String>,
    /// Optimistic concurrency: fail with `conflict` (exit 5) unless the task
    /// is still at this rev, so a concurrent edit is reported instead of
    /// clobbered. `tasqx show <ref> --json` reports the current `_rev`, and
    /// a modify of one task prints the new one. For one task only.
    #[arg(long, value_name = "REV")]
    pub(crate) expected_rev: Option<i64>,
    /// Act as this claim holder, for a task claimed with `claim --holder`.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
    /// Override another holder's live claim; the event records whose.
    #[arg(long)]
    pub(crate) force_claim: bool,
    /// Change the tasks of a filter or a range without the question.
    #[arg(long)]
    pub(crate) yes: bool,
}
