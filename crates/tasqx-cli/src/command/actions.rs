//! The subcommands of `check`, `git`, `note` and `tokens`.

use clap::Subcommand;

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
