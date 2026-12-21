//! How much fits: the rows of the list, a page, the open task and its scrolling.

use std::rc::Rc;

use ratatui::text::Line;
use serde_json::Value;

use super::app::App;
use crate::render;
use crate::theme::Ctx;
use crate::tui::list::Mode;
use crate::tui::reader::{place, Paper, Place, Sheet};
use crate::tui::{self, first_visible};

impl App {
    /// Rows the list gets: the frame less the header, the blank line under
    /// it, the column labels, the blank line above the key bar, and the bar.
    pub(super) fn list_rows(&self) -> usize {
        (self.ls.size.1 as usize).saturating_sub(5).max(1)
    }

    /// How the rows are laid out at this size: one margin cell at each side,
    /// and a selected title that may take at most half the list.
    pub(super) fn fit(&self) -> tui::task_row::Fit {
        let rows = self.list_rows();
        tui::task_row::Fit {
            width: (self.ls.size.0 as usize).saturating_sub(2),
            cols: self.cols,
            title_lines: (rows / 2).max(1),
            context: rows >= 3,
            project: self.projects > 1,
        }
    }

    /// The tasks the list shows beside the selection: its lines less the
    /// selected row's extra ones. Half of it is what ctrl-d and ctrl-u move.
    pub(super) fn page(&self) -> usize {
        let extra = self
            .marked()
            .map_or(0, |f| tui::task_row::height(f, true, &self.fit()) - 1);
        self.list_rows().saturating_sub(extra).max(1)
    }

    /// The list's viewport: the first task shown and how many are shown, all
    /// of them whole. What [`draw_list`](super::draw) lays out and the page keys move from.
    pub(super) fn viewport(&self) -> (usize, usize) {
        let len = self.ls.matches.len();
        let page = self.page();
        let first = first_visible(self.ls.cursor, len, page);
        (first, page.min(len - first))
    }

    /// The text of the open task, at the width its title column leaves.
    pub(super) fn text(&self) -> Rc<Vec<Line<'static>>> {
        let Some((card, facts)) = self.card().zip(self.marked()) else {
            return Rc::default();
        };
        let fit = self.fit();
        let paper = Paper {
            theme: &self.theme,
            caps: &self.caps,
            time_format: self.time_format,
            now: self.now,
        };
        let sheet = Sheet {
            width: fit.width.saturating_sub(fit.indent()),
            title: fit.cuts_title(facts),
        };
        card.lines(&paper, sheet)
    }

    /// The selected task's row facts.
    fn marked(&self) -> Option<&tui::task_row::Facts> {
        self.ls.selected().map(|i| &self.facts[i])
    }

    /// Where the reader stands in the list, once it is open.
    pub(super) fn place(&self) -> Option<Place> {
        let facts = self.marked().filter(|_| self.ls.mode == Mode::Detail)?;
        let above = self.ls.cursor - self.viewport().0;
        let own = tui::task_row::height(facts, true, &self.fit());
        Some(place(self.list_rows(), above, own, self.text().len()))
    }

    /// Lines of the open task shown at once.
    pub(super) fn view(&self) -> usize {
        self.place().map_or(1, |p| p.view.max(1))
    }

    /// A render context at `cols` cells, for the printed renderers.
    fn ctx_at(&self, cols: usize) -> Ctx {
        Ctx {
            theme: self.theme.clone(),
            caps: self.caps,
            cols,
            time_format: self.time_format,
        }
    }

    /// `list`'s summary line for the header, at `w` cells, once per width.
    pub(super) fn summary_at(&self, w: usize) -> Rc<String> {
        self.summary.get(w, || {
            let tasks: Vec<&Value> = self.rows.iter().map(|r| &r.task).collect();
            render::table_summary(
                &self.ctx_at(w),
                &render::Summary {
                    tasks: &tasks,
                    rows: &self.table,
                    count: self.rows.len() as i64,
                    total: self.rows.len() as i64,
                    label: Some(&self.filter),
                    now: self.now,
                    day_grouped: false,
                },
            )
        })
    }

    /// The open text's lines and how many of them show; none while the list
    /// is all there is.
    pub(super) fn laid_out(&self) -> (usize, usize) {
        if self.ls.mode != Mode::Detail {
            return (0, 0);
        }
        (self.text().len(), self.view())
    }

    /// [`App::laid_out`] while the text shown is task `id`'s, else nothing.
    pub(super) fn laid_out_for(&self, id: &str) -> (usize, usize) {
        match &self.detail {
            Some(card) if card.id == id => self.laid_out(),
            _ => (0, 0),
        }
    }

    pub(super) fn max_scroll(&self) -> usize {
        if self.ls.mode != Mode::Detail {
            return 0;
        }
        self.text().len().saturating_sub(self.view())
    }
}
