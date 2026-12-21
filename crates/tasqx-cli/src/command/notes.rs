//! The quick notes: `note` with its subverbs, and `notes`.

use clap::{Args, Subcommand};

/// Capture a quick note: an idea, a URL to read later (maps to note.add,
/// D241). Not a task: no urgency, no `@working`, no report.
///
/// `tasqx note <ID>` prints one note whole; `tasqx note <ID> <SUBVERB>`
/// changes it. The subverb follows the id, so a note may open with any
/// word, `edit` included.
#[derive(Args)]
#[command(
    override_usage = "tasqx note <TEXT>... [--project <PROJECT>]\n       tasqx note <ID> [edit <TEXT>... | archive | unarchive | rm | promote <task|memory>]",
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true,
    after_help = crate::docs::cmddoc::after_help("note")
)]
pub(crate) struct Note {
    #[command(subcommand)]
    pub(crate) action: Option<NoteAction>,
    /// The note's text, stored verbatim; several words are joined by spaces.
    #[arg(required = true)]
    pub(crate) text: Vec<String>,
    /// File it under this project. Omitted, the note has none.
    #[arg(long, add = crate::complete::candidates::projects())]
    pub(crate) project: Option<String>,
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

/// List notes, newest first (maps to note.list, D241).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("notes"))]
pub(crate) struct Notes {
    /// Only notes holding an http:// or https:// link.
    #[arg(long)]
    pub(crate) links: bool,
    /// Archived notes instead of open ones.
    #[arg(long, conflicts_with = "all")]
    pub(crate) archived: bool,
    /// Open and archived notes.
    #[arg(long)]
    pub(crate) all: bool,
    /// Only notes whose text contains this, ignoring case.
    #[arg(long, value_name = "TEXT")]
    pub(crate) search: Option<String>,
    /// Only notes filed under this project.
    #[arg(long, add = crate::complete::candidates::projects())]
    pub(crate) project: Option<String>,
}
