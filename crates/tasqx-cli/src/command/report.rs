//! The verbs that sum the store up: `report`, `chart` with its kinds, and
//! `dashboard`.

use clap::{Args, Subcommand, ValueHint};

use crate::command::parsers::{window_parser, MAX_CHART_DAYS, MAX_CHART_WEEKS};

/// Grouped summary report (maps to report.summary), or a self-contained
/// HTML review with `--html` (DESIGN.md §8).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("report"))]
pub(crate) struct Report {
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
    pub(crate) args: Vec<String>,
    /// Emit a single self-contained HTML report (inline CSS + SVG, no
    /// external requests) instead of the terminal table.
    #[arg(long)]
    pub(crate) html: bool,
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
    pub(crate) out: Option<String>,
    /// Count cancelled tasks too. By default a report excludes cancelled
    /// tasks, unless the filter itself names a status (DESIGN D24).
    ///
    /// With `--html` it puts cancelled tasks in the page's search index
    /// (D212); the outcomes section counts cancellations either way, and
    /// the band, standup, grid and chart keep D24's exclusion.
    #[arg(long)]
    pub(crate) all: bool,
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
    pub(crate) since: Option<String>,
    /// The other end of `--since`'s window: excludes anything at or after
    /// this instant.
    #[arg(long, value_name = "WHEN", allow_hyphen_values = true)]
    pub(crate) until: Option<String>,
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
    pub(crate) metrics: Option<Vec<String>>,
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
    pub(crate) outcomes: bool,
    /// Embed annotation bodies in the HTML page (newest three per task),
    /// behind a toggle. Off by default (D212): the page is a file meant
    /// to be shared, and bodies are where client detail lives.
    #[arg(long, requires = "html")]
    pub(crate) with_notes: bool,
}

/// Native terminal charts from the event log (DESIGN.md §8).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("chart"))]
pub(crate) struct Chart {
    /// Which chart; bare `chart` draws `throughput`.
    #[command(subcommand)]
    pub(crate) kind: Option<ChartKind>,
}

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

/// Open the dashboard: an overview screen over the working set, deadlines,
/// blocked work, projects, burndown and token spend (DESIGN.md §12-D58).
///
/// The same screen a bare `tasqx` opens on a terminal, spelled explicitly —
/// so it works when the bare invocation is switched off, and so scripts can
/// ask for the panels as data with `--json`.
///
/// Needs a terminal of at least 56x14, and says so rather than drawing a
/// half screen. `--json` needs neither: it opens nothing.
#[derive(Args)]
#[command(alias = "dash", after_help = crate::docs::cmddoc::after_help("dashboard"))]
pub(crate) struct Dashboard {
    /// Which panels `--json` answers with, comma-separated
    /// (now,next,due,blocked,recent,projects,burndown,tokens). Narrows
    /// `dashboard.panels` for this call only, and only on the `--json`
    /// path — the interactive screen still reads `dashboard.panels` from
    /// config (#152).
    #[arg(long, value_name = "LIST")]
    pub(crate) panels: Option<String>,
}
