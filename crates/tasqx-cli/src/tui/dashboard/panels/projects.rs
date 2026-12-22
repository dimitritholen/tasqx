//! PROJECTS: a bar, a count and the time per project.

use ratatui::text::{Line, Span};
use tasqx_core::markdown::dur_compact;

use super::bars::{bar_spans, name_and_bar};
use super::fit::{cell, empty, mid, more, width_of, window};
use super::styles::Styles;
use super::{cursor_cell, Cursor, PanelCtx};
use crate::render;
use crate::tui::dashboard::model::{self, Dashboard};
use crate::tui::task_row as row;

/// The columns PROJECTS draws, measured once over every project, so the name,
/// the bar and the figures stand at the same cells on every row, on screen or
/// not (D318, style D).
struct ProjectCols {
    name: usize,
    bar: usize,
    open: usize,
    overdue: usize,
    time: usize,
    top: usize,
}

/// Where the bar and the cells after it sit in [`ProjectCols::row`].
const BAR_SPANS: std::ops::Range<usize> = 3..7;

impl ProjectCols {
    fn of(rows: &[model::ProjectRow], w: usize) -> Self {
        let widest = |f: &dyn Fn(&model::ProjectRow) -> String| {
            rows.iter().map(|r| row::cells(&f(r))).max().unwrap_or(0)
        };
        let top = rows.iter().map(|r| r.open).max().unwrap_or(0);
        let mut c = ProjectCols {
            name: 0,
            bar: 0,
            open: widest(&Self::open),
            time: match widest(&Self::time) {
                0 => 0,
                n => n + 2,
            },
            // Room for the word on every row, whether anything is overdue or
            // not and for as many as are open, so the first task to run late
            // moves no bar and no count (D318).
            overdue: 2 + row::cells(&format!("{top} overdue")),
            top,
        };
        // The cursor, the default's star, a space either side of the bar and
        // one before the panel's rule, as the list keeps.
        let free = |c: &ProjectCols| w.saturating_sub(6 + c.open + c.overdue + c.time);
        // The times are the first to go: they are the one column EFFORT also
        // speaks for, and a bar shorter than this compares nothing.
        if free(&c) < 24 {
            c.time = 0;
        }
        if free(&c) < 8 {
            c.overdue = 0;
        }
        let left = free(&c);
        let names = rows.iter().map(|r| r.name().unwrap_or("(none)"));
        (c.name, c.bar) = name_and_bar(names, left);
        c
    }

    fn open(r: &model::ProjectRow) -> String {
        format!("{} open", r.open)
    }

    // Estimate and tracked come from `report.summary` and stay there:
    // deriving them locally would fork D24's scope rule, which is the thing
    // that decides whether cancelled work counts.
    fn time(r: &model::ProjectRow) -> String {
        if r.tracked_secs == 0 && r.est_secs == 0 {
            return String::new();
        }
        format!(
            "{}/{}",
            dur_compact(r.tracked_secs),
            dur_compact(r.est_secs)
        )
    }

    fn row(
        &self,
        r: &model::ProjectRow,
        on: bool,
        s: &Styles,
        unicode: bool,
    ) -> Vec<Span<'static>> {
        let star = if r.is_default { "*" } else { " " };
        let time = match self.time {
            0 => String::new(),
            n => format!("{:>n$}", Self::time(r)),
        };
        // Last, and only when there is something: nothing stands after it to
        // move, and no separator waits for it. Only the words take the style:
        // an underline over a padding ran down the column as blanks.
        let late = match r.overdue {
            n if n > 0 && self.overdue > 0 => format!("{n} overdue"),
            _ => String::new(),
        };
        let gap = self.overdue.saturating_sub(row::cells(&late) + 2);
        let [before, whole, end, after] = bar_spans(
            r.open as f64,
            self.top as f64,
            self.bar,
            s.chart_open,
            unicode,
        );
        vec![
            cursor_cell(on, s, unicode),
            Span::styled(star.to_string(), s.accent),
            Span::styled(
                cell(r.name().unwrap_or("(none)"), self.name, unicode),
                if r.archived { s.muted } else { s.project },
            ),
            before,
            whole,
            end,
            after,
            Span::styled(
                format!("{:>1$}", Self::open(r), self.open),
                if r.open > 0 { s.plain } else { s.muted },
            ),
            Span::styled(time, s.muted),
            Span::raw(" ".repeat(2.min(self.overdue))),
            Span::styled(late, s.overdue),
            Span::raw(" ".repeat(gap)),
        ]
    }
}

pub(super) fn projects_body(
    dash: &Dashboard,
    ctx: &PanelCtx,
    cursor: Cursor,
) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height, ctx.unicode());
    let rows = &dash.projects.rows;
    if rows.is_empty() {
        return empty("no projects yet — tasqx init <name>", ctx);
    }
    // Focused, the panel also lists the most urgent open tasks of the project
    // under the cursor (D313): which project to work in is half a decision
    // until it says what is waiting there. Its rows are reserved before the
    // table is windowed, so a long project list cannot push it off.
    let here = rows.get(cursor.row).map(|r| r.name());
    let urgent = match here {
        Some(name) if cursor.shown => model::urgent_in(dash, name),
        _ => Vec::new(),
    };
    // The whole preview when the table keeps its floor of three rows (one of
    // them the `…N more` line); as much of it as fits beside that floor when
    // it does not, and none when not even one task would show.
    let table_floor = rows.len().min(3);
    let reserve = match (height as usize).saturating_sub(table_floor) {
        room if !urgent.is_empty() && room >= 3 => (2 + urgent.len()).min(room),
        _ => 0,
    };
    let visible = (height as usize).saturating_sub(reserve).max(1);
    let (start, room, hidden) = window(cursor.row, rows.len(), visible);
    let cols = ProjectCols::of(rows, w);
    let mut out: Vec<Line<'static>> = rows
        .iter()
        .enumerate()
        .skip(start)
        .take(room)
        .map(|(n, r)| {
            let on = cursor.shown && n == cursor.row;
            let mut spans = cols.row(r, on, s, unicode);
            if on {
                // The bar keeps its own colour on its own ground: in the
                // band's text colour it was a hole in the band.
                let after = spans.split_off(BAR_SPANS.end);
                let bar = spans.split_off(BAR_SPANS.start);
                let end = w.saturating_sub(width_of(&spans) + width_of(&bar));
                spans = crate::tui::band(spans, s.selected, 0);
                spans.extend(bar);
                spans.extend(crate::tui::band(after, s.selected, end));
            }
            Line::from(spans)
        })
        .collect();

    // What is off the bottom, and how much of it is worth scrolling to. The
    // panel is sized to the projects with work in them (`model::demand`), so on
    // a real store the rows below the fold are mostly the ones saying `0 open`
    // — and "…14 more" would send a reader after fourteen rows of nothing. It
    // says which kind of nothing instead. They stay reachable with `j`: a row
    // the cursor can land on and the panel will not name is the invisible-field
    // failure, and counting them is not the same as hiding them.
    if hidden > 0 {
        let idle = rows
            .iter()
            .skip(start + room)
            .filter(|r| r.open == 0)
            .count();
        let text = if idle == hidden {
            format!("{}, nothing open", more(hidden, unicode))
        } else {
            more(hidden, unicode)
        };
        out.push(Line::from(Span::styled(
            row::cut(&text, w, unicode),
            s.muted,
        )));
    }
    let left = (height as usize).saturating_sub(out.len());
    if !urgent.is_empty() && left >= 3 {
        let name = here.flatten().unwrap_or("(no project)");
        out.push(Line::default());
        let tail = format!("{}most urgent", mid(unicode));
        out.push(Line::from(vec![
            Span::styled("  ".to_string(), s.muted),
            Span::styled(
                row::cut(name, w.saturating_sub(row::cells(&tail) + 2), unicode),
                s.project,
            ),
            Span::styled(tail, s.muted),
        ]));
        let id_w = urgent
            .iter()
            .map(|t| row::cells(&format!("#{}", t.short_id)))
            .max()
            .unwrap_or(3);
        for t in urgent.iter().take(left - 2) {
            let id = render::pad(&format!("#{}", t.short_id), id_w);
            let room = w.saturating_sub(id_w + 6);
            out.push(Line::from(vec![
                Span::styled("    ".to_string(), s.muted),
                Span::styled(id, s.accent),
                Span::styled("  ".to_string(), s.muted),
                Span::styled(row::cut(t.title(), room, unicode), s.plain),
            ]));
        }
    }
    out
}
