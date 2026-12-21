//! The text under the task: what decides first, bookkeeping last.

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use serde_json::Value;

use super::card::{Paper, Sheet};
use super::{facts, notes};
use crate::render;
use crate::theme::{Caps, Ctx};
use crate::tui::browser::wrap_body;
use crate::tui::task_row::cells;

/// Lines being collected, with the paper they are drawn on.
pub(super) struct Body<'a> {
    pub(super) paper: &'a Paper<'a>,
    pub(super) width: usize,
    out: Vec<Line<'static>>,
}

impl Body<'_> {
    pub(super) fn push(&mut self, spans: Vec<Span<'static>>) {
        self.out.push(Line::from(spans));
    }

    /// A blank line before the next part, unless this is the first.
    pub(super) fn part(&mut self) {
        if !self.out.is_empty() {
            self.out.push(Line::default());
        }
    }

    /// A part's heading and the quiet words beside it, or under it where the
    /// two do not fit on one line.
    pub(super) fn heading(&mut self, label: &str, tail: &str) {
        self.part();
        let label = Span::styled(label.to_string(), self.paper.style("table.label"));
        let muted = self.paper.style("muted");
        if cells(&label.content) + 4 + cells(tail) <= self.width {
            self.push(vec![label, Span::styled(format!("    {tail}"), muted)]);
        } else {
            self.push(vec![label]);
            self.hang(Vec::new(), tail, muted);
        }
    }

    /// `text` wrapped behind `lead`, its later lines hanging under the first.
    pub(super) fn hang(&mut self, lead: Vec<Span<'static>>, text: &str, style: Style) {
        let indent: usize = lead.iter().map(|s| cells(&s.content)).sum();
        let mut lead = Some(lead);
        for line in wrap_body(text, self.width.saturating_sub(indent)) {
            let mut spans = lead
                .take()
                .unwrap_or_else(|| vec![Span::raw(" ".repeat(indent))]);
            spans.push(Span::styled(line, style));
            self.push(spans);
        }
    }
}

/// The task's text on this sheet.
///
/// The order is the reader's, not the store's (D341): whether it can be worked
/// on and by when, the last thing somebody wrote, what has to be true for it to
/// be done, the other facts, the older notes, and the dates and counters
/// nobody opens a task for at the end.
pub(super) fn lines(task: &Value, paper: &Paper, sheet: Sheet) -> Vec<Line<'static>> {
    // The values are laid out here, in ratatui's styles, so the shared walk
    // hands them over without a painted escape in them.
    let plain = Ctx {
        theme: paper.theme.clone(),
        caps: Caps {
            ansi: false,
            ..*paper.caps
        },
        cols: sheet.width,
        time_format: paper.time_format,
    };
    let rows = render::detail_rows(&plain, task, paper.now);
    let mut body = Body {
        paper,
        width: sheet.width,
        out: Vec::new(),
    };
    if sheet.title {
        let title = render::san(task["title"].as_str().unwrap_or_default());
        body.hang(Vec::new(), &title, Style::default());
        body.part();
    }
    facts::summary(&mut body, task, &rows);
    let notes = notes::of(task, &rows, &plain, paper.now);
    notes::latest(&mut body, &notes);
    facts::checks(&mut body, &rows);
    facts::table(&mut body, &rows, facts::Which::Work);
    notes::earlier(&mut body, &notes);
    facts::table(&mut body, &rows, facts::Which::Record);
    body.out
}

/// A card that could not be read: the reason, and nothing else.
pub(super) fn sentence(why: &str, paper: &Paper, width: usize) -> Vec<Line<'static>> {
    let mut body = Body {
        paper,
        width,
        out: Vec::new(),
    };
    body.hang(Vec::new(), why, paper.style("warn"));
    body.out
}
