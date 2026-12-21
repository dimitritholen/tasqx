//! The task row the dashboard's TASKS panel and `pick` both draw (D312).
//!
//! One line per task: the cursor cell, the ID, the title, and a reserved
//! right edge for the one fact that decides what to do with the task now —
//! its running clock, that it is blocked, that it is overdue, or when it is
//! due. The selected task gets room: its whole title, wrapped, and one quieter
//! line under it for priority, urgency, estimate and tags, or, when its timer
//! runs, for how long this run has gone and since when.
//!
//! Two screens, one layout. The rows used to be `list`'s table row in `pick`
//! and a hand-built copy of it on the dashboard, and both cut the selected
//! title to whatever the gauge, the tags and the date columns left over. The
//! printed tables keep their gauge and rail (terminal-style.md §4); a screen
//! with a cursor has a selection to spend the room on instead.
//!
//! Everything here is measured, wrapped, cut and padded in the cells the
//! ratatui buffer draws ([`cells`]), on grapheme boundaries, so a wide or
//! combining character never straddles the edge and the edge is never pushed
//! off the row.

mod context;
mod draw;
mod facts;
mod fit;
mod look;
mod text;
mod title;

pub(crate) use draw::lines;
#[cfg(test)]
pub(crate) use facts::Edge;
pub(crate) use facts::{late, Facts};
pub(crate) use fit::{height, Columns, Fit};
pub(crate) use look::{Ground, Look};
pub(crate) use text::{cells, cut, cut_head, fill, head};
pub(crate) use title::title_lines;

#[cfg(test)]
mod tests;
