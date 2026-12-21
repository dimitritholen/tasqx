//! How much fits: the rows of the list, a page, the card and its scrolling.

use std::rc::Rc;

use serde_json::Value;

use super::app::App;
use crate::render;
use crate::theme::Ctx;
use crate::tui::list::Mode;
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
        let extra = self.ls.matches.get(self.ls.cursor).map_or(0, |&i| {
            tui::task_row::height(&self.facts[i], true, &self.fit()) - 1
        });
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

    /// Rows the card gets: the frame less the blank line and the key bar.
    pub(super) fn detail_rows(&self) -> usize {
        (self.ls.size.1 as usize).saturating_sub(2).max(1)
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

    /// The card for the task under the cursor, painted, one entry per line:
    /// `show`'s own rendering (D122) at this screen's width, built once per
    /// (task, rev, width) rather than on every frame (#36).
    pub(super) fn card(&self) -> Rc<Vec<String>> {
        let Some(sel) = self.selected() else {
            return Rc::default();
        };
        let cols = (self.ls.size.0 as usize).saturating_sub(2);
        match &self.detail {
            Some((id, Ok(task))) if *id == sel.short_id => {
                let rev = task.get("_rev").and_then(Value::as_i64).unwrap_or(0);
                self.memo.card.get((*id, rev, cols), || {
                    render::task_detail(&self.ctx_at(cols), task, self.now)
                        .lines()
                        .map(str::to_string)
                        .collect()
                })
            }
            Some((id, Err(why))) if *id == sel.short_id => {
                Rc::new(vec![self.theme.paint("warn", why, &self.caps)])
            }
            _ => Rc::default(),
        }
    }

    /// `list`'s summary line for the header, at `w` cells, once per width.
    pub(super) fn summary_at(&self, w: usize) -> Rc<String> {
        self.memo.summary.get(w, || {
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

    pub(super) fn max_scroll(&self) -> usize {
        if self.ls.mode != Mode::Detail {
            return 0;
        }
        self.card().len().saturating_sub(self.detail_rows())
    }
}
