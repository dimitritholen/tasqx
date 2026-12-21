//! The verbs on a task's notes: `annotate` and `unannotate`.

use clap::Args;

/// Annotate a task (maps to annotation.add), correct one note in place
/// with `--edit <annotation>` (maps to annotation.update, D165), or move it
/// to another task with `--move <annotation> --to <task>` (maps to
/// annotation.move, D211). A note is named by its full id, a unique prefix
/// of 8+ characters, or the `[n]` position `tasqx show` prints.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("annotate"))]
pub(crate) struct Annotate {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Replace the body of this annotation instead of adding one; its id,
    /// timestamp and position are kept.
    #[arg(long, value_name = "ANNOTATION")]
    pub(crate) edit: Option<String>,
    /// Move this annotation to the task named by `--to` instead of adding
    /// one; its id, text and timestamp are kept (maps to annotation.move,
    /// D211).
    #[arg(
        long = "move",
        value_name = "ANNOTATION",
        requires = "to",
        conflicts_with_all = ["edit", "text"]
    )]
    pub(crate) move_: Option<String>,
    /// The task `--move` sends the annotation to: short_id or UUID.
    #[arg(long, value_name = "TASK", requires = "move_", add = crate::complete::candidates::task_ids())]
    pub(crate) to: Option<String>,
    /// The annotation text; `-`, or nothing on a pipe, reads it from
    /// stdin; nothing on a terminal opens $VISUAL/$EDITOR.
    pub(crate) text: Vec<String>,
}

/// Permanently scrub one annotation's text by id (maps to
/// annotation.remove).
///
/// A hard delete (D113): the body is overwritten in the store, not merely
/// hidden, so a secret pasted into a note is actually gone. `tasqx undo`
/// does not cover this — there is nothing left to restore.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("unannotate"))]
pub(crate) struct Unannotate {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// The annotation: its full id, a unique prefix of 8+ characters, or the
    /// `[n]` position `tasqx show <ref>` prints.
    pub(crate) annotation_id: String,
}
