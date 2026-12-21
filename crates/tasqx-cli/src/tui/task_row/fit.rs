//! The columns a list of rows shares, and the rows one task takes.

use super::facts::Facts;
use super::text::cells;
use super::title::title_lines;

/// Cells between the ID column and the title.
pub(super) const ID_GAP: usize = 3;

/// Cells between the title and the right edge.
pub(super) const EDGE_GAP: usize = 2;

/// The cursor cell: the marker and a space.
pub(super) const CURSOR: usize = 2;

/// The narrowest title worth drawing before the edge gives way.
const MIN_TITLE: usize = 8;

/// The widest project column; a longer name is cut.
const MAX_PROJECT: usize = 16;

/// The columns every row of one list shares, measured over the WHOLE list
/// rather than the rows on screen: a layout sized to what is showing would
/// move the titles sideways on every scroll and every keystroke of a search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Columns {
    pub id_w: usize,
    pub edge_w: usize,
    /// The project column between the title and the edge: none, unless
    /// [`Fit::with_projects`] gave it one.
    pub project_w: usize,
}

impl Columns {
    pub(crate) fn of<'a>(rows: impl IntoIterator<Item = &'a Facts>) -> Self {
        let mut c = Columns::default();
        for f in rows {
            c.id_w = c.id_w.max(cells(&format!("#{}", f.short_id)));
            c.edge_w = c.edge_w.max(f.edge.width());
        }
        c
    }

    /// Room for `f`'s edge as it reads now: a clock that has grown a digit
    /// since the list was measured (`59m` to `1h`) widens the column rather
    /// than spilling past the row.
    pub(crate) fn widen(&mut self, f: &Facts) {
        self.edge_w = self.edge_w.max(f.edge.width());
    }
}

/// How one row is laid out: `width` cells, the list's shared columns, and
/// at most `title_lines` lines for a selected title.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fit {
    pub width: usize,
    pub cols: Columns,
    pub title_lines: usize,
    /// Whether the selected row may spend a line on its context.
    pub context: bool,
    /// Whether the context names the task's project: on a list that spans
    /// several and draws no project headings (`pick`), it is the one place
    /// the reader can see the field a search may have matched on.
    pub project: bool,
}

impl Fit {
    /// Where the title column starts, which is where whatever stands under a
    /// task stands too.
    pub(crate) fn indent(&self) -> usize {
        CURSOR + self.cols.id_w + ID_GAP
    }

    /// Whether the selected row had to cut `f`'s title.
    pub(crate) fn cuts_title(&self, f: &Facts) -> bool {
        let (w, _) = self.title_w();
        title_lines(&f.title, w, self.title_lines + 1, false).len() > self.title_lines
    }

    /// The title column's width, and whether the edge column is drawn. The
    /// edge gives way only when keeping it would leave the title less than
    /// [`MIN_TITLE`] cells: past that, the row is a deadline with no task.
    pub(super) fn title_w(&self) -> (usize, bool) {
        let rest = self.width.saturating_sub(self.indent());
        let edge = self.cols.edge_w + EDGE_GAP;
        let (title, edge_on) = if self.cols.edge_w > 0 && rest >= edge + MIN_TITLE {
            (rest - edge, true)
        } else {
            (rest, false)
        };
        let project = match self.cols.project_w {
            0 => 0,
            w => w + EDGE_GAP,
        };
        (title.saturating_sub(project).max(1), edge_on)
    }

    /// This layout with a project column, for a list that spans several
    /// projects and has no cursor to name the selected one (`watch`, D321).
    /// Rows of one project get none. Without `always`, the column is taken only
    /// when every title still fits beside it.
    pub(crate) fn with_projects(mut self, rows: &[Facts], always: bool) -> Self {
        let mut names: Vec<&str> = rows.iter().filter_map(|f| f.project.as_deref()).collect();
        names.sort_unstable();
        names.dedup();
        if names.len() < 2 {
            return self;
        }
        let widest = names.into_iter().map(cells).max().unwrap_or(0);
        let mut with = self;
        with.cols.project_w = widest.min(MAX_PROJECT);
        let (title_w, _) = with.title_w();
        if always || rows.iter().all(|f| cells(&f.title) <= title_w) {
            self = with;
        }
        self
    }
}

/// How many lines the row takes: one, or for the selected row its wrapped
/// title plus the context line. What the list windows with, so a selection
/// near the bottom scrolls far enough to show all of itself.
pub(crate) fn height(f: &Facts, selected: bool, fit: &Fit) -> usize {
    if !selected {
        return 1;
    }
    let (title_w, _) = fit.title_w();
    title_lines(&f.title, title_w, fit.title_lines, false).len() + usize::from(fit.context)
}
