//! The task-detail view tasqx renders for itself.
//!
//! Every MCP tool returns pretty-printed JSON, which means the detail screen a
//! user sees is composed by whichever agent is asking, in that conversation.
//! Two callers get two layouts for one task. This module is the answer: one
//! task, one rendering, decided here rather than downstream.
//!
//! It is deliberately PURE — no store, no clock, no environment, no theme. That
//! is not tidiness: output that depends on any of those is not identical between
//! callers, which is the entire property this exists to provide. `now` is a
//! parameter for the same reason `compute_attribution` takes one.
//!
//! Two spellings live here, and D146 says which is which: the tables
//! ([`task_detail`], [`task_brief`]) and the box card ([`task_card`],
//! [`task_brief_card`]). The box card is a DOCUMENT BLOCK, and the CLI's rail
//! card is a SCREEN — a screen knows the terminal it found and may reflow and
//! paint; a block is pasted into a chat reply or a pull request, where the only
//! thing holding a box together is that every line is the same number of cells.
//! So the card's geometry is fixed rather than fitted, and it stays as pure as
//! everything else in this module.

mod annotations;
mod brief;
mod card;
mod card_fields;
mod card_frame;
mod card_text;
mod cells;
mod detail;
mod next;
mod stalled;
mod time;

#[cfg(test)]
mod time_tests;

pub use brief::{brief_tail_text, task_brief};
pub use card::{task_brief_card, task_card, CardOpts};
pub use card_frame::{Borders, CARD_WIDTH};
pub use card_text::width;
pub use detail::{git_ref_lines, task_detail};
pub(crate) use next::task_next;
pub use stalled::{silent_short, silent_words, stalled_line, StalledWords};
pub use time::{dur_compact, fmt_duration, fmt_instant, fmt_stamp, DetailOpts, TimeFormat};
