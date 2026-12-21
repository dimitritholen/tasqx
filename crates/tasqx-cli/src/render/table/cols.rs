//! The task table's columns, fitted to the terminal.

use crate::columns;
use crate::columns::{Column, GAP};
use crate::render::width;

/// One row of the `task.list` table, as plain text — measured, not yet painted.
///
/// The cells are built ONCE and the layout is computed FROM them, because a
/// column can only be sized to content that already exists. The alternative the
/// table used to run — constants in a header format string, and every cell
/// cut to fit them — sized the columns to nothing at all: `DUE` held 22 cells
/// on a store with no due dates and `TASK` held 36 on a 150-cell terminal, so
/// the widest gap in the table sat where there was no data and the titles that
/// had some were the ones truncated.
pub(crate) struct TaskRow {
    pub(super) sid: String,
    pub(super) urg: String,
    pub(super) ramp: f64,
    pub(super) prio: String,
    pub(super) title: String,
    pub(super) project: String,
    pub(crate) due: String,
    pub(crate) overdue: bool,
    pub(super) tags: String,
    /// The role/glyph pair for the left rail (`None` on an ordinary row —
    /// see [`rail_marker`]).
    pub(super) rail: Option<(&'static str, &'static str)>,
    /// The role/text pair for the STATUS marker column (`None` when the row's
    /// status is ordinary open work — see [`status_marker`]).
    pub(super) marker: Option<(&'static str, String)>,
}

/// The width of every column of one table, in cells. A `0` means the column is
/// ABSENT — not empty-but-drawn — and neither its header nor its gap is emitted.
#[derive(Clone, Copy)]
pub(crate) struct TaskCols {
    /// The left rail: `0` when no visible row has a state to show, else
    /// [`TaskCols::RAIL`] — glyph plus the one space that keeps it off a
    /// four-digit id.
    pub(super) rail: usize,
    pub(super) id: usize,
    /// The whole urgency cell, priority letter included: `H 17.9`.
    pub(super) urg: usize,
    pub(super) title: usize,
    pub(super) marker: usize,
    pub(super) project: usize,
    pub(super) due: usize,
    pub(super) tags: usize,
}

impl TaskCols {
    /// Floors: below these a column stops carrying information, so the table
    /// overflows the terminal rather than shrinking past them.
    const MIN_TITLE: usize = 20;
    const MIN_PROJECT: usize = 8;
    const MIN_TAGS: usize = 8;
    /// A cut date must still read as a date. [`due_cell`] spells the longest
    /// one `tomorrow 23:59`; `tomorrow` alone is the shortest prefix of that
    /// which is still an answer.
    const MIN_DUE: usize = 8;
    /// The rail's own width: one glyph and one space. Not a column that
    /// shrinks — there is nothing between one cell and none.
    const RAIL: usize = 2;
    /// The priority letter and the space between it and the urgency number.
    /// `P` used to be a column of its own, which cost a cell of gap on either
    /// side to say something about the number two columns over.
    pub(super) const PRIO: usize = 2;
    /// [`urgency_meter`]'s four cells plus the space after them. Zero without
    /// Unicode, where the gauge is not drawn at all.
    pub(super) const METER: usize = 5;
    /// `cancelled` is the longest word this column ever holds; a cut STATUS
    /// still has to stay a word (or the header `STATUS` itself), not a single
    /// ambiguous letter.
    const MIN_MARKER: usize = 6;
    /// Ceilings. A column wider than this stops earning its cells: the eye
    /// loses the row across a 90-cell title, and the tail of a tag list or a
    /// project name identifies far less than its head. Overflow goes to the
    /// ellipsis, not to the column — and the cells stay available to the
    /// neighbours that can still use them.
    const MAX_TITLE: usize = 72;
    const MAX_PROJECT: usize = 24;
    const MAX_TAGS: usize = 28;
    /// `cancelled` (9) plus a little room; a marker never needs more than a
    /// status word or one glyph.
    const MAX_MARKER: usize = 11;

    /// Everything left of `TASK`, as one column the fitter never touches: the
    /// rail is glued to the id with no gap, and the urgency cell is a
    /// composite whose parts are sized by their own constants.
    pub(crate) fn head(&self) -> usize {
        self.rail + self.id + GAP + self.urg
    }

    /// Size the columns to the rows, then to the terminal.
    ///
    /// A column every row leaves empty is DROPPED. That is the visible half of
    /// this function: a store with no due dates was spending 24 cells on a
    /// `DUE` column that could never hold anything, and the reader saw it as the
    /// table falling apart between `PROJECT` and `TAGS`.
    ///
    /// `when_label` is the header the date column will be printed under — `DUE`
    /// for [`task_table`], `WHEN` for [`agenda_text`], whose column holds
    /// whichever of `due`/`scheduled` put the row on the calendar. It is a
    /// PARAMETER rather than a constant because a column is sized to its own
    /// header as well as to its content (the `sized` closure below), so a label
    /// chosen by the caller and a width computed from a different one is a
    /// header that can overhang its column by exactly the difference — the
    /// misalignment this whole function exists to end, rebuilt one caller over.
    pub(crate) fn fit(
        rows: &[TaskRow],
        budget: usize,
        when_label: &str,
        unicode: bool,
    ) -> TaskCols {
        let meter_w = if unicode { Self::METER } else { 0 };
        let max_of = |f: fn(&TaskRow) -> &str| rows.iter().map(|r| width(f(r))).max().unwrap_or(0);
        // A column is as wide as its widest cell OR its own header, whichever
        // asks for more — a label that does not fit its column is the same
        // misalignment one row up.
        let sized = |content: usize, label: &str| {
            if content == 0 {
                0
            } else {
                content.max(width(label))
            }
        };

        // The marker column's content isn't measured through `f: fn(&TaskRow)
        // -> &str` like the others (it lives behind an `Option`), so it gets
        // its own max rather than going through `max_of`.
        let marker_content = rows
            .iter()
            .filter_map(|r| r.marker.as_ref())
            .map(|(_, text)| width(text))
            .max()
            .unwrap_or(0);

        let mut c = TaskCols {
            // Droppable like `DUE` and for the same reason (D51): a store with
            // nothing blocked and no timer running would otherwise indent
            // every row by two cells to hold a column that can never say
            // anything.
            rail: if rows.iter().any(|r| r.rail.is_some()) {
                Self::RAIL
            } else {
                0
            },
            // The id column keeps a floor of 4 rather than sizing to its digits:
            // ids grow monotonically, and a table that shifted left by a cell
            // the day the store passed #999 would look like the bug this
            // function fixes.
            id: max_of(|r| &r.sid).max(4),
            // `r.urg` is the number alone; the cell it is measured for also
            // holds the priority letter and the gauge in front of it.
            urg: (max_of(|r| &r.urg) + Self::PRIO + meter_w).max(width("URG")),
            title: sized(max_of(|r| &r.title), "TASK").max(width("TASK")),
            marker: sized(marker_content, "STATUS"),
            project: sized(max_of(|r| &r.project), "PROJECT"),
            due: sized(max_of(|r| &r.due), when_label),
            tags: sized(max_of(|r| &r.tags), "TAGS"),
        };
        c.title = c.title.min(Self::MAX_TITLE);
        c.marker = c.marker.min(Self::MAX_MARKER);
        c.project = c.project.min(Self::MAX_PROJECT);
        c.tags = c.tags.min(Self::MAX_TAGS);

        // The shrink and drop passes are `columns::fit`'s, which is where they
        // live for every table (#352). They were found HERE, on a real store:
        // "shrink the least important column first" cut PROJECT and TAGS to
        // their floors while a 68-cell TASK column sat untouched, so cells come
        // off whichever column is widest, and ties go right, so TASK, the
        // leftmost of these, is cut last. Among the rest, a tie cuts STATUS,
        // then TAGS, then PROJECT, and DUE last: a date cut to `due 2026-0…`
        // says nothing, while a project or tag cut by the same cell still
        // identifies itself. At every floor and still over,
        // columns drop from the right: TAGS, DUE, PROJECT, then STATUS. STATUS
        // goes last because on a store where some row is not open work, that
        // fact is the reason to open the table at all. The rail is never
        // dropped. It costs two cells, it carries the two facts a reader most
        // needs off a narrow terminal (what is running, what is stuck), and
        // there is no smaller version of it to fall back to.
        let w = columns::fit(
            &[
                Column::fixed(c.head()),
                Column::shrinks(c.title, Self::MIN_TITLE),
                Column::drops(c.marker, Self::MIN_MARKER).tie_rank(4),
                Column::drops(c.project, Self::MIN_PROJECT).tie_rank(2),
                Column::drops(c.due, Self::MIN_DUE).tie_rank(1),
                Column::drops(c.tags, Self::MIN_TAGS).tie_rank(3),
            ],
            budget,
        );
        (c.title, c.marker, c.project, c.due, c.tags) = (w[1], w[2], w[3], w[4], w[5]);
        c
    }
}

#[cfg(test)]
mod tests;
