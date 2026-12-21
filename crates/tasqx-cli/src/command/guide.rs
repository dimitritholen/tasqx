//! The verbs that explain tasqx itself: `docs`, `about` and `manual`.

use clap::{Args, ValueHint};

/// Open the English user guide in your browser: one self-contained HTML file
/// (inline CSS + JS, no external requests), generated from this binary.
///
/// Needs no store and no network. The file IS the deliverable and opening it
/// is a courtesy, so a missing browser is never an error — the launch is
/// attempted, a failure is reported on stderr with the path, and the command
/// exits 0. That keeps `docs` headless/CI-safe by default rather than by flag.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("docs"))]
pub(crate) struct Docs {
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
    pub(crate) out: Option<String>,
    /// Write the file but never launch a browser. Prints the path instead.
    #[arg(long)]
    pub(crate) no_open: bool,
    /// Write the HTML to stdout instead of a file (pipe it anywhere).
    #[arg(long)]
    pub(crate) stdout: bool,
    /// Write ONE captured screen as a standalone page — the terminal
    /// styling of the guide, nothing else — to --out, or to stdout. An
    /// unknown name exits 2 listing the screens there are.
    // Excludes --no-open: nothing here opens a browser, and a flag that
    // suppresses something that never happens reads as if it did.
    // `--stdout` stays compatible: it is what this already does without
    // `--out`, so spelling it changes nothing.
    #[arg(long, value_name = "NAME", conflicts_with = "no_open")]
    pub(crate) screen: Option<String>,
}

/// Who made tasqx, where to find it, and what build this is.
/// Prints the author, two links, this build's version and commit, and the
/// store it would open. Needs no store and no network.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("about"))]
pub(crate) struct About {
    /// Print the third-party notices instead: the attribution and licence
    /// texts of the embedding model compiled into this binary (D196).
    #[arg(long)]
    pub(crate) notices: bool,
}

/// Browse the complete manual in your terminal: a themed, navigable guide.
/// `tasqx manual` prints the table of contents; `tasqx manual <command|topic>`
/// opens that page, or both where a name is a command and a topic
/// (`projects`, `daemon`). Needs no store and no network.
#[derive(Args)]
#[command(alias = "man", after_help = crate::docs::cmddoc::after_help("manual"))]
pub(crate) struct Manual {
    /// A command (e.g. `init`), an alias, or a topic slug (e.g. `filters`).
    pub(crate) topic: Option<String>,
}
