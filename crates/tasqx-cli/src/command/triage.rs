//! The triage inbox and the verbs that empty it: `triage`, `accept`,
//! `decline` and `duplicate`.

use clap::Args;

/// The triage inbox, oldest first: proposals waiting to be accepted,
/// declined or marked a duplicate, with the tool that filed each and the
/// task it was found on (D238).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("triage"))]
pub(crate) struct Triage;

/// Accept a task in triage: it becomes pending (maps to task.triage).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("accept"))]
pub(crate) struct Accept {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
}

/// Decline a task in triage: it is cancelled, the reason kept as a note
/// (maps to task.triage).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("decline"))]
pub(crate) struct Decline {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Why it was declined; stored as a note on the task.
    #[arg(long)]
    pub(crate) reason: Option<String>,
    /// The claim holder acting, for a task claimed with `claim --holder` (D236).
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
    /// Act although another holder has a live claim on it (D236).
    #[arg(long)]
    pub(crate) force_claim: bool,
}

/// Mark a task in triage a duplicate of another: it is cancelled, its
/// notes move to the original and the two are linked (maps to task.triage).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("duplicate"))]
pub(crate) struct Duplicate {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// The task it repeats.
    #[arg(long, value_name = "ID", add = crate::complete::candidates::task_ids())]
    pub(crate) of: String,
    /// The claim holder acting, for a task claimed with `claim --holder` (D236).
    #[arg(long, value_name = "ID")]
    pub(crate) holder: Option<String>,
    /// Act although another holder has a live claim on it (D236).
    #[arg(long)]
    pub(crate) force_claim: bool,
}
