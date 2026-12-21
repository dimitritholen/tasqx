//! The verbs that read one task: `show`, `brief`, `why` and `history`.

use clap::Args;

/// Show a task's full detail incl. tags/annotations/deps (maps to task.get).
#[derive(Args)]
#[command(alias = "get", after_help = crate::docs::cmddoc::after_help("show"))]
pub(crate) struct Show {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Print the task as a 72-column box-drawn card, for pasting into a document.
    #[arg(long)]
    pub(crate) card: bool,
    /// With --card: draw the borders with + - | instead of box-drawing characters.
    #[arg(long, requires = "card")]
    pub(crate) ascii: bool,
}

/// Everything needed before starting a task, in one read (maps to task.brief).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("brief"))]
pub(crate) struct Brief {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// How many memory hits to show.
    #[arg(long, value_name = "N")]
    pub(crate) memory_limit: Option<u64>,
    /// Print the task as a 72-column box-drawn card, for pasting into a document.
    #[arg(long)]
    pub(crate) card: bool,
    /// With --card: draw the borders with + - | instead of box-drawing characters.
    #[arg(long, requires = "card")]
    pub(crate) ascii: bool,
}

/// Explain a task's urgency breakdown (maps to task.get + the urgency formula).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("why"))]
pub(crate) struct Why {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Print the task as a 72-column box-drawn card, for pasting into a document.
    #[arg(long)]
    pub(crate) card: bool,
    /// With --card: draw the borders with + - | instead of box-drawing characters.
    #[arg(long, requires = "card")]
    pub(crate) ascii: bool,
}

/// Show one task's recorded events, newest first (maps to event.list).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("history"))]
pub(crate) struct History {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// How many events to show, newest first (default 50). Maps to
    /// `event.list`'s `limit`.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    pub(crate) limit: Option<u64>,
}
