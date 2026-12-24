//! The verbs that carry the store in and out: `export`, `import` and `sync`.

use clap::{Args, Subcommand, ValueHint};

/// Export tasks as canonical JSON (maps to store.export).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("export"))]
pub(crate) struct Export {
    /// Optional filter DSL.
    // Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
    // `List::filter`.
    #[arg(add = crate::complete::candidates::filter_words())]
    pub(crate) filter: Vec<String>,
    /// Widen a filtered export's docs/projects to ones that carry no
    /// project. Refused on an unfiltered export — there is
    /// nothing to widen from.
    #[arg(long)]
    pub(crate) include_unscoped: bool,
    /// Write the document to this file instead of stdout. The file is
    /// replaced whole (written beside it, then renamed over it), so an
    /// interrupted export never leaves half a backup.
    #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
    pub(crate) out: Option<String>,
}

/// Import tasks from a file, or `-` for stdin (maps to store.import).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("import"))]
pub(crate) struct Import {
    /// Path to a canonical JSON document (`{tasks, projects,
    /// default_project, docs}`, as `tasqx export` writes) or a bare array
    /// of tasks, or `-` for stdin.
    // A line comment, not a doc one: clap renders doc comments into
    // `--help`, and why a hint was chosen is not something a user reading
    // help needs. `FilePath` even though `-` is also accepted — a shell
    // offering the stdin sentinel would be noise, and a user who wants it
    // types one character.
    #[arg(value_hint = ValueHint::FilePath)]
    pub(crate) file: String,
    /// Run the import and roll it back: report every renumbering,
    /// merge and refusal against this store without writing anything.
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// Merge a task this store already holds instead of replacing it:
    /// union its notes, checks, tags and edges, take each field
    /// from the side whose event last wrote it, and count tracked time
    /// from both stores' histories together.
    #[arg(long)]
    pub(crate) merge: bool,
}

/// Sync this store with its remote: pull, merge, push.
///
/// Pulls every snapshot the remote holds, merges each into this store the
/// way `import --merge` does, and pushes the result back, retrying from
/// the pull when another machine pushed in between. The remote is a
/// connector, `tasqx-remote-<name>` on PATH, chosen by `sync setup`.
#[derive(Args)]
#[command(
    after_help = crate::docs::cmddoc::after_help("sync"),
    args_conflicts_with_subcommands = true
)]
pub(crate) struct Sync {
    #[command(subcommand)]
    pub(crate) action: Option<SyncAction>,
    /// Print the connector, the last version synced and when, and sync nothing.
    #[arg(long)]
    pub(crate) status: bool,
    /// How the daemon runs it (D366). It ends when stdin does.
    #[arg(long, hide = true, conflicts_with = "status")]
    pub(crate) automatic: bool,
    /// How the daemon runs one that a client asked for (D379). It ends the same.
    #[arg(long, hide = true, conflicts_with_all = ["status", "automatic"])]
    pub(crate) asked: bool,
}

#[derive(Subcommand)]
pub(crate) enum SyncAction {
    /// Choose the remote. Without a connector it offers the OneDrive, Dropbox
    /// and iCloud Drive folders on this computer, another folder, or R2.
    ///
    /// With a connector it asks what that one needs and records it beside this
    /// store once it accepts your answers.
    ///
    /// Also sets the sync passphrase every snapshot is encrypted with before
    /// the connector sees it. For a new copy it proposes six random words,
    /// which you can replace by your own. Your own is asked for twice at a
    /// prompt that does not echo, or read from `TASQX_SYNC_PASSPHRASE`, never
    /// from `--set`. Keep it: without it nobody can read the copy, and every
    /// machine syncing with the remote needs the same one. It is kept in
    /// `<store>.sync.key` beside the store, readable by you alone.
    Setup {
        /// The connector's name: `dir` runs `tasqx-remote-dir` from PATH.
        /// Required when stdin is not a terminal.
        connector: Option<String>,
        /// Answer one of the connector's questions without being asked
        /// (`--set path=/mnt/share/tasqx`); repeat for more. Required for
        /// every question when stdin is not a terminal. A secret is refused
        /// here, since argv lands in shell history and `ps`: answer it at the
        /// prompt, which does not echo, or in `TASQX_SYNC_<KEY>` (the key
        /// upper-cased, e.g. `TASQX_SYNC_SECRET_ACCESS_KEY`).
        #[arg(long = "set", value_name = "KEY=VALUE")]
        set: Vec<String>,
        /// How the daemon runs one step for the desktop app (D381): the question
        /// is a line of JSON on stdin. It ends when stdin does.
        #[arg(long, hide = true, conflicts_with_all = ["connector", "set"])]
        asked: bool,
    },
    /// Join the R2 copy of another computer with its join code. Without a code,
    /// show the join code of this one.
    ///
    /// The code holds the settings that are not secret: the account ID, the
    /// bucket, the Access Key ID and the object key. It shows where it leads
    /// and asks first. Then you type the R2 secret and the passphrase of the
    /// copy, which are tried before anything is saved. Without a terminal, put
    /// them in `TASQX_SYNC_SECRET_ACCESS_KEY` and `TASQX_SYNC_PASSPHRASE`.
    ///
    /// Only an R2 setup has a code. For a folder, run `tasqx sync setup` and
    /// choose the folder that holds the copy.
    Join {
        /// The code, as `tasqx sync join` on the other computer shows it.
        /// Capitals, dashes and spaces do not matter.
        code: Vec<String>,
    },
}
