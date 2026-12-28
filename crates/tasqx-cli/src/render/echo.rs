//! The write echoes (D126): what a terminal answers after a verb changed
//! something.
//!
//! Every one of them is `add`'s card from D122(b), and this module is the one
//! builder behind all of them. A task echo is two lines inside `show`'s rail:
//!
//! ```text
//! ▌ #50  Fix token refresh race on Android
//! ▶ started   H ▄▄▄▄ 17.2   mobile   due tomorrow 17:00   +bug   est 4h
//!   #49  stopped after 5m · Ship the v2 pricing page
//! ```
//!
//! The first line is the task the command named, in its state AFTER the write.
//! The second opens with the outcome and what changed, which are bold, and then
//! `list`'s facts in `list`'s order (urgency cell, project, due, tags, est),
//! which are not. Bold means "this write changed it" and nothing else, because
//! under NO_COLOR bold is the only emphasis that survives. The rail cell of the
//! second line carries `▶` or `⊘` when the task is running or blocked after the
//! write, and `▌` otherwise; those two glyphs never appear anywhere else on the
//! card. Any other task the write moved gets one line underneath, with its own
//! `▶`/`⊘` in the same rail column.
//!
//! The eighteen verbs used to answer in eighteen dialects: instants in
//! nanoseconds, `blocked=true`, `task(s)`, `->`, a title on the second line or
//! none at all. That is what this replaced, and why there is one builder.
//!
//! A terminal that cannot draw Unicode (a legacy console) gets the same card
//! fitted to its width, without the rail and in ASCII (`*`/`B` at column 0,
//! ` - ` for ` · `). Off a terminal the same words print in ASCII too, and are
//! never fitted, because a pipe has no width; with no emphasis to mark the
//! change, `modify` says in words what it set.

use std::collections::HashMap;

mod bulk;
mod card;
mod context;
mod fact;
mod fit;
mod folded;
mod imported;
mod lifecycle;
mod links;
mod modified;
mod notes;
mod project;
mod redone;
mod renumbered;
mod sync;
mod sync_automatic;
#[cfg(test)]
mod test_support;
mod undone;

pub use bulk::several;
pub(crate) use bulk::{question, tasks, SHOWN};
pub use imported::imported;
pub use lifecycle::{added, adjusted, claim_released, claimed, done, started, stopped};
pub use links::{
    annotated, annotation_removed, check_changed, dep_changed, git_event, tag_changed, Change,
};
pub use modified::{modified, replaced_title, status_changed};
pub use notes::{budget_note, checks_note, export_note, forced_note, similar_notes};
pub use project::{
    default_switched, note_line, project_archived, project_created, project_unarchived,
};
pub use redone::{redone, redone_step};
pub(crate) use renumbered::not_kept;
pub use renumbered::renumbered_words;
pub use sync::{sync_set_up, sync_status, synced};
pub use sync_automatic::sync_automatic;
pub use undone::{undone, undone_step};

/// Titles of the other tasks a write moved, read back by the verb, keyed by
/// short id. A missing entry prints the id alone.
pub type Titles = HashMap<i64, String>;

#[cfg(test)]
mod tests;
