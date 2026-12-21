//! The verbs that choose among tasks: `list`, `agenda`, `next` and `pick`.

use clap::Args;

use crate::command::parsers::{window_parser, MAX_AGENDA_DAYS};

/// List tasks (maps to task.list). Bare `tasqx` shows the working set.
#[derive(Args)]
#[command(alias = "ls", alias = "l", after_help = crate::docs::cmddoc::after_help("list"))]
pub(crate) struct List {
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
    pub(crate) filter: Vec<String>,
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
    pub(crate) sort: Vec<String>,
    /// Cap the number of rows returned. Maps to `task.list`'s `limit`.
    /// Defaults to 100 when omitted, and is clamped to 10,000 even when
    /// given explicitly.
    #[arg(long)]
    pub(crate) limit: Option<u64>,
    /// Skip this many matching rows before `--limit` is applied. Maps to
    /// `task.list`'s `offset`.
    #[arg(long)]
    pub(crate) offset: Option<u64>,
    /// Return only these task fields (repeatable, or comma-separated) —
    /// see `tasqx docs` for the valid names. Maps to `task.list`'s
    /// `fields`; an unknown name is refused by the engine, same as above.
    #[arg(long, value_delimiter = ',')]
    pub(crate) fields: Vec<String>,
    /// Choose work as this holder: with `@working` (the default), tasks anyone else
    /// has claimed are left out (D236). Without it the list is a view and shows them.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
}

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
#[derive(Args)]
#[command(alias = "ag", alias = "cal", after_help = crate::docs::cmddoc::after_help("agenda"))]
pub(crate) struct Agenda {
    /// Filter DSL, e.g. "project:work +api" (default: the working set).
    // Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
    // `List::filter` for why the pre-pass and not `allow_hyphen_values`.
    // Being named `filter` is what puts this positional under
    // `argv::tests::every_filter_positional_is_registered`, which fails the
    // build unless `agenda` is in `FILTER_COMMANDS` too.
    #[arg(add = crate::complete::candidates::filter_words())]
    pub(crate) filter: Vec<String>,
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
    pub(crate) days: Option<usize>,
}

/// Print the single highest-urgency unblocked task (the "what now" button).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("next"))]
pub(crate) struct Next {
    /// Filter DSL, ANDed with `@working` (default: `@working` alone).
    ///
    /// Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
    /// `List::filter`. Unlike `list`/`pick`, a caller's filter never
    /// REPLACES `@working` — it narrows it — so `tasqx next project:x`
    /// still skips blocked and backlog tasks in that project rather than
    /// widening to every status the way `tasqx list project:x` does.
    #[arg(add = crate::complete::candidates::filter_words())]
    pub(crate) filter: Vec<String>,
    /// Print the task as a 72-column box-drawn card, for pasting into a document.
    #[arg(long)]
    pub(crate) card: bool,
    /// With --card: draw the borders with + - | instead of box-drawing characters.
    #[arg(long, requires = "card")]
    pub(crate) ascii: bool,
    /// Choose as this holder: a task anyone else has claimed is never picked
    /// (D236). Default `user`, the shell.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
}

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
#[derive(Args)]
#[command(alias = "p", alias = "fzf", after_help = crate::docs::cmddoc::after_help("pick"))]
pub(crate) struct Pick {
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
    pub(crate) filter: Vec<String>,
    /// Choose as this holder: a task anyone else has claimed is not offered,
    /// and `s` starts as this holder (D236). Default `user`, the shell.
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
}
