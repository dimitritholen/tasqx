//! The verb `memory` and its subcommands.

use clap::{Args, Subcommand, ValueHint};

use crate::command::parsers::{mode_parser, scope_parser, similarity_parser};

/// Memory: store and search knowledge docs + annotations (DESIGN.md §12-D41).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("memory"))]
pub(crate) struct Memory {
    #[command(subcommand)]
    pub(crate) action: MemoryAction,
}

#[derive(Subcommand)]
pub(crate) enum MemoryAction {
    /// Store a knowledge doc (maps to memory.add). Body is stored verbatim.
    Add {
        /// Doc title.
        title: String,
        /// Body text — multi-line markdown is fine.
        body: String,
        /// Where this came from: a path, URL, or ticket.
        #[arg(long)]
        source: Option<String>,
        /// Optional project scope. Omitted, the doc stays global.
        #[arg(long, add = crate::complete::candidates::projects())]
        project: Option<String>,
        /// Mark the doc standing: a ruling meant for every session of its
        /// scope, kept until cleared and sent to MCP clients at session start
        /// (D156, D157).
        #[arg(long)]
        standing: bool,
    },
    /// Browse docs without a query (maps to memory.list). Newest first.
    ///
    /// On a terminal this opens a full-screen browser: j/k to move, / to
    /// search, Enter to read a doc. Piped, under --json, or with --limit or
    /// --offset it prints a table instead, one doc per line.
    List {
        /// Max rows to return. Omit for everything from `--offset` on. Asking
        /// for a page prints the table, never the browser.
        #[arg(long)]
        limit: Option<u64>,
        /// How many matching docs to skip. Like `--limit`, prints the table.
        #[arg(long, default_value_t = 0)]
        offset: u64,
        /// Restrict to docs stored with this project.
        #[arg(long, add = crate::complete::candidates::projects())]
        project: Option<String>,
        /// Only standing docs. Like `--limit`, prints the table.
        #[arg(long)]
        standing: bool,
        /// With --project, also list docs that have no project (D250). Prints the table.
        #[arg(long, requires = "project")]
        include_unscoped: bool,
        /// Only docs that have no project (D250). Prints the table.
        #[arg(long, conflicts_with_all = ["project", "include_unscoped"])]
        unscoped_only: bool,
    },
    /// Correct a doc in place (maps to memory.update).
    Update {
        /// The doc UUID, as printed by `memory add`/`memory search`/`memory list`.
        id: String,
        /// New title. Omit to leave it unchanged.
        #[arg(long)]
        title: Option<String>,
        /// New body. Omit to leave it unchanged.
        #[arg(long)]
        body: Option<String>,
        /// New source. Omit to leave it unchanged.
        #[arg(long)]
        source: Option<String>,
        /// New project scope. Omit to leave it unchanged.
        #[arg(long, add = crate::complete::candidates::projects())]
        project: Option<String>,
        /// Clear the project scope, making the doc unscoped (D251).
        #[arg(long, conflicts_with = "project")]
        no_project: bool,
        /// Set or clear the standing flag. Omit to leave it unchanged.
        #[arg(long, value_name = "true|false")]
        standing: Option<bool>,
        /// Optimistic concurrency: fail with `conflict` (exit 5) unless the
        /// doc is still at this rev. Supplied automatically from the doc's
        /// current rev when omitted.
        #[arg(long, value_name = "REV")]
        expected_rev: Option<i64>,
    },
    /// Search docs + annotations by meaning and words (maps to memory.search).
    Search {
        /// Search words. Matched as phrases, so hyphens and dots are safe.
        ///
        /// Deliberately NOT named `filter`: this is FTS text, not the filter
        /// DSL, so the argv hyphen pre-pass must leave it alone.
        #[arg(required = true)]
        query: Vec<String>,
        /// Max hits (default 10).
        // Finding #16 (audit-2026-09): `--limit 0` used to reach `memory.search`
        // as a genuine zero-wide request and come back "0 hit(s)" with the
        // same "every term was required" hint a real miss gets — blaming the
        // query for a limit the user typed. Same floor as `--days`/`--weeks`.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        limit: Option<u64>,
        /// What to search (default: all).
        // The spellings used to be listed in the line above as well. Clap now
        // prints `[possible values: ...]` from the parser itself, and two
        // renderings of one vocabulary in one help entry is the smaller version
        // of the drift this whole change is about.
        #[arg(long, value_parser = scope_parser())]
        scope: Option<String>,
        /// Treat the query as raw FTS5 syntax (prefix*, AND/OR, columns).
        /// Words only: it searches as `--mode lexical`, and the engine
        /// refuses it beside a mode that runs meaning.
        #[arg(long)]
        raw: bool,
        /// How to match (default: hybrid, meaning and words fused; lexical
        /// forces exact words).
        #[arg(long, value_parser = mode_parser())]
        mode: Option<String>,
        /// The floor a match by meaning must reach, 0 to 1 (default 0.30).
        #[arg(long, value_name = "N", value_parser = similarity_parser)]
        min_similarity: Option<f64>,
        /// Only docs whose source starts with PREFIX (literal,
        /// case-sensitive); annotations are left out.
        #[arg(long, value_name = "PREFIX")]
        source_prefix: Option<String>,
    },
    /// Show one doc whole, by id (maps to memory.get).
    // #229 item 7: `get` is the name a reader already knows — it is
    // `memory.get` on the API and `tasqx_browse` `get_memory` on MCP — so `memory get`
    // is an alias here rather than an unrecognised-subcommand error with no
    // did-you-mean.
    #[command(alias = "get")]
    Show {
        /// The doc UUID, as printed by `memory add` and `memory search`.
        id: String,
    },
    /// Check the files and symbols docs cite against this git checkout
    /// (D235): ok, missing_path, missing_symbol or unverifiable per doc.
    ///
    /// A doc cites its `source` (a `<repo>/<path>` key) and every backticked
    /// `path`, `path:line` or `path::symbol` in its body. Paths are checked
    /// for existence and symbols by a text search in the named file, in the
    /// git toplevel of the current directory. A report: exits 0 when stale.
    Verify {
        /// One doc UUID. Omit to check every doc.
        id: Option<String>,
        /// Only docs stored with this project.
        #[arg(long, conflicts_with = "id", add = crate::complete::candidates::projects())]
        project: Option<String>,
    },
    /// Remove a doc by id (maps to memory.remove).
    Rm {
        /// The doc UUID, as printed by `memory add` and `memory search`.
        id: String,
    },
    /// Import markdown files as docs: one doc per file (maps to memory.add).
    Import {
        /// A file, or a directory whose *.md files are imported (non-recursive).
        // `AnyPath`, not `FilePath`: this verb genuinely takes either, and
        // `FilePath` sorts every directory below every file in the listing —
        // backwards for the form most people use.
        //
        // Optional only because `--refresh` takes no path at all; every other
        // invocation still has to name one, which is what
        // `required_unless_present` keeps true.
        #[arg(value_hint = ValueHint::AnyPath, required_unless_present = "refresh")]
        path: Option<String>,
        /// Re-read every already-imported doc whose file changed since, and
        /// name the ones whose file is gone (maps to memory.refresh).
        // No path and no --project: the sweep reads what the store itself
        // recorded at import time (D180) and keeps each doc's own scope, so
        // either argument would be a value it has to ignore.
        #[arg(long, conflicts_with_all = ["path", "project"])]
        refresh: bool,
        /// Scope every imported doc to this project. Omitted, they stay
        /// global, same as `memory add` with no `--project`; re-importing the
        /// same directory with a different one MOVES the scope (#657).
        #[arg(long, add = crate::complete::candidates::projects())]
        project: Option<String>,
    },
}
