//! One body-builder per panel: model in, styled lines out.
//!
//! Nothing here draws chrome, and nothing here knows where on the screen it is
//! — a builder is handed a width, a height and a cursor, and returns at
//! most that many lines. The screen composites; these fill.
//!
//! **Every string is cut in Rust before it becomes a `Span`.** ratatui does clip
//! a `Paragraph` to its rect, but a silent clip loses the ellipsis that tells
//! the reader something was cut, and a double-width grapheme straddling the last
//! cell is exactly the artefact cutting on a grapheme prevents. Widths are
//! measured as the buffer draws them, a grapheme at a time (`task_row::cells`),
//! never in chars and never over a whole string: the two disagree on Arabic.

use jiff::civil::Date;
use jiff::ToSpan;
use ratatui::layout::Size;
use ratatui::style::{Modifier, Style as RtStyle};
use ratatui::text::{Line, Span};

use crate::render;
use crate::theme::{Caps, Theme};
use crate::tokens;
use crate::tui::task_row as row;
use crate::tui::{first_visible, rt_style};

use tasqx_core::markdown::dur_compact;

use super::charts;
use super::model::{self, Dashboard, PanelId, Sort, TaskGroup};

/// Where the reader is in this panel, and whether this panel is the one they
/// are reading.
///
/// `row` places the viewport in every list panel — a panel keeps its position
/// while focus is elsewhere, so Tab comes back to where you left off. `shown`
/// only decides whether the glyph is drawn: eight panels each drawing a cursor
/// would say nothing about which one the keys act on, and the rule already
/// carries panel focus.
///
/// The two-cell column is reserved on EVERY row of a list panel whether or not
/// the glyph lands on it — the `id_width` lesson, one column over. A column that
/// appears only under the cursor reflows the panel on every `j`, and a column
/// that appears only on focus makes Tab shift the text sideways.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cursor {
    pub row: usize,
    pub shown: bool,
}

/// The reserved cursor cell for one row: the glyph, or the space it would take.
///
/// A glyph, and a colour only on top of it: a theme that paints its ground
/// lays the selected band over the row (D301), but a cursor drawn in colour
/// alone is invisible under `NO_COLOR` — the reasoning `rule_label` already
/// records for panel focus.
fn cursor_cell(at: bool, s: &Styles, unicode: bool) -> Span<'static> {
    let glyph = if !at {
        "  "
    } else if unicode {
        "▸ "
    } else {
        "> "
    };
    Span::styled(glyph, if at { s.accent } else { s.muted })
}

/// Right-align `right` against `left` inside `cells`, cutting `left` if needed.
fn split_row(left: &str, right: &str, cells: usize, unicode: bool) -> String {
    let rw = row::cells(right);
    if rw + 1 >= cells {
        return row::cut(right, cells, unicode);
    }
    let room = cells - rw - 1;
    let l = row::cut(left, room, unicode);
    format!("{}{}{}", l, " ".repeat(room - row::cells(&l) + 1), right)
}

struct Styles {
    muted: RtStyle,
    accent: RtStyle,
    warn: RtStyle,
    overdue: RtStyle,
    active: RtStyle,
    project: RtStyle,
    /// The charts' own colours (`theme::CHART_ROLES`, D318).
    chart_open: RtStyle,
    chart_scope: RtStyle,
    chart_done: RtStyle,
    chart_time: RtStyle,
    /// An axis, or a seam between tiles.
    frame: RtStyle,
    plain: RtStyle,
    /// The one figure of a tile or a line that is read first.
    strong: RtStyle,
    /// The selected row's band (`surface.selected`, D301): empty under a
    /// theme that paints no ground, so the glyph stays the whole cursor.
    selected: RtStyle,
    /// The band under the selected task's context line
    /// (`surface.context`, D312).
    context: RtStyle,
}

fn styles(theme: &Theme, caps: &Caps) -> Styles {
    Styles {
        muted: rt_style(theme.role("muted"), caps),
        accent: rt_style(theme.role("accent"), caps),
        warn: rt_style(theme.role("warn"), caps),
        overdue: rt_style(theme.role("overdue"), caps),
        active: rt_style(theme.role("timer.active"), caps),
        project: rt_style(theme.role("project"), caps),
        chart_open: rt_style(theme.role("chart.open"), caps),
        chart_scope: rt_style(theme.role("chart.scope"), caps),
        chart_done: rt_style(theme.role("chart.done"), caps),
        chart_time: rt_style(theme.role("chart.time"), caps),
        frame: rt_style(theme.role("card.frame"), caps),
        plain: RtStyle::default(),
        strong: rt_style(theme.role("card.strong"), caps),
        selected: rt_style(theme.role("surface.selected"), caps),
        context: rt_style(theme.role("surface.context"), caps),
    }
}

/// A sentence for a panel with nothing to show.
///
/// An empty body reads as a hung screen — the rule `pick` states in its own
/// tests. Every panel here answers, even when the answer is "nothing".
///
/// Wrapped when the panel is narrower than the sentence and has the rows for
/// it, so the end of the answer is not lost; cut with an ellipsis otherwise.
fn empty(text: &str, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let text = if ctx.unicode() {
        text.to_string()
    } else {
        text.replace('—', "-")
    };
    let mut rows: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match rows.last_mut() {
            Some(r) if row::cells(r) + 1 + row::cells(word) <= ctx.w => {
                r.push(' ');
                r.push_str(word);
            }
            _ => rows.push(word.to_string()),
        }
    }
    if rows.len() > ctx.height as usize {
        rows = vec![text];
    }
    rows.iter()
        .map(|r| Line::from(Span::styled(row::cut(r, ctx.w, ctx.unicode()), ctx.s.muted)))
        .collect()
}

/// Everything a panel body needs to know about the frame it draws into, as
/// one value. `next_body` used to carry eight loose parameters under a
/// too_many_arguments allow, three of them derivable from the others (`s`
/// from theme+caps, `unicode` from caps) and rebuilt its ramp styles from a
/// second theme+caps pair — this struct is that named pain, closed.
struct PanelCtx<'a> {
    s: Styles,
    w: usize,
    height: u16,
    theme: &'a Theme,
    caps: &'a Caps,
    /// Whether the terminal has braille glyphs (`theme::draws_braille`).
    braille: bool,
}

impl PanelCtx<'_> {
    fn unicode(&self) -> bool {
        self.caps.unicode
    }
}

/// Build one panel's body.
pub fn body(
    id: PanelId,
    dash: &Dashboard,
    size: Size,
    cursor: Cursor,
    theme: &Theme,
    caps: &Caps,
    braille: bool,
) -> Vec<Line<'static>> {
    let Size { width, height } = size;
    let ctx = PanelCtx {
        s: styles(theme, caps),
        w: width as usize,
        height,
        theme,
        caps,
        braille,
    };
    let mut lines = match id {
        PanelId::Tasks => tasks_body(dash, &ctx, cursor),
        PanelId::Projects => projects_body(dash, &ctx, cursor),
        PanelId::Pulse => pulse_body(dash, &ctx),
        PanelId::Effort => effort_body(dash, &ctx),
        PanelId::Burndown => burndown_body(dash, &ctx),
        PanelId::Tokens => tokens_body(dash, &ctx),
        PanelId::Activity => activity_body(dash, &ctx),
        PanelId::Slot => Vec::new(),
    };
    lines.truncate(height as usize);
    // The last word on the rectangle. Every builder fits its line to the
    // width, and at a handful of cells there is nothing left to give way.
    if id != PanelId::Tasks {
        for l in &mut lines {
            let spans = std::mem::take(&mut l.spans);
            l.spans = clip(spans, width as usize, caps.unicode);
        }
    }
    lines
}

/// `(first line, lines to draw, lines still hidden below)` for a list panel,
/// placed so the cursor's line is on screen.
///
/// The viewport is DERIVED here and stored nowhere. `App` keeps a row index and
/// is deliberately never told the terminal's height — the same division
/// `pick::first_visible` makes, and this is that function, reused rather than
/// re-derived.
///
/// Two shipped defects are encoded in the arithmetic and must survive:
///
/// * The marker line is only reserved when there is something to mark.
///   Reserving it unconditionally left a blank row at the bottom of every panel
///   scrolled to its end — the marker had nothing to say, and the row it had
///   taken stayed empty.
/// * A single-row panel spends its row on DATA, never on the count of the data
///   it is not showing. With `visible == 1` the marker took the only line there
///   was, so BLOCKED and RECENT at 80x24 read `…3 more` and `…31 more` and
///   showed no task at any position — panels that had become counters for their
///   own emptiness.
///
/// The marker line is reserved BEFORE the viewport is placed, not after. Sized
/// against the unreduced height, the last screenful puts the cursor on the
/// `…N more` row.
fn window(cursor: usize, len: usize, visible: usize) -> (usize, usize, usize) {
    let visible = visible.max(1);
    let start = first_visible(cursor, len, visible);
    if len - start <= visible || visible == 1 {
        // The last screenful, or a viewport with no line to spare: nothing is
        // hidden below, so no line is reserved and the panel fills.
        return (start, (len - start).min(visible), 0);
    }
    // Something IS hidden below, so the marker takes a line and the viewport is
    // placed AGAIN against the room that is left. Placed once, against the
    // unreduced height, the last row of a scrolled panel is the `…N more` line
    // and the cursor sits on it.
    let room = visible - 1;
    let start = first_visible(cursor, len, room);
    let drawn = if len - start > room {
        room
    } else {
        (len - start).min(visible)
    };
    (start, drawn, len - start - drawn)
}

fn more_line(hidden: usize, s: &Styles, w: usize, unicode: bool) -> Option<Line<'static>> {
    (hidden > 0).then(|| {
        Line::from(Span::styled(
            row::cut(&format!("…{hidden} more"), w, unicode),
            s.muted,
        ))
    })
}

/// The TASKS panel: one list, grouped by project, each row the shared task
/// row (D312).
///
/// Five panels folded in here (D80). What each of them selected on is the
/// row's right edge now — the running clock, `blocked`, `! overdue` or the
/// deadline in `due_cell`'s words — and what was RECENT is a sort, cycled
/// with `s`. The selected row takes the room its title needs and one quieter
/// line of context under it; every other row is one line, so the queue stays
/// a list the eye can run down.
fn tasks_body(dash: &Dashboard, ctx: &PanelCtx, cursor: Cursor) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height, ctx.unicode());
    let t = &dash.tasks;
    if t.total == 0 {
        return empty("nothing open — everything is done or waiting", ctx);
    }

    // The drawn body is headings and rows interleaved, but the CURSOR walks
    // rows only, so the window is computed over rows and the headings are laid
    // in around whatever it chose.
    //
    // Headings are dropped entirely when they would cost more than they say. A
    // panel with one row of space spent it on `▍ work — 5 open` and drew no
    // task at all, which is a heading for nothing: the group's whole meaning is
    // the rows under it. Half the panel is the line — below that the rows win,
    // and the project is still on every row's own group when the panel grows.
    //
    // The panel's selection keeps its room while focus is elsewhere, so Tab
    // moves the cursor between panels without reflowing either of them; only
    // the marker and the band follow focus.
    let fit = tasks_fit(t, w, height);
    let (headings, start, room, hidden) = tasks_window(t, &fit, height, cursor.row);
    let look = row::Look::of(ctx.theme, ctx.caps);

    let mut out: Vec<Line<'static>> = Vec::new();
    let mut idx = 0usize; // the row index the cursor is expressed in
    for g in &t.groups {
        let first = idx;
        let last = idx + g.rows.len();
        idx = last;
        // A group entirely above or below the window contributes nothing —
        // not even its heading, which would otherwise announce a project whose
        // rows are all off screen.
        if last <= start || first >= start + room {
            continue;
        }
        if headings {
            out.push(group_heading(g, s, w, unicode));
        }
        for (n, task) in g.rows.iter().enumerate() {
            let at = first + n;
            if at < start || at >= start + room {
                continue;
            }
            let on = at == cursor.row;
            let lines = row::lines(&task.row, on, on && cursor.shown, &fit, &look, unicode);
            for (line, ground) in lines {
                let band = match ground {
                    row::Ground::Plain => None,
                    row::Ground::Selected => Some(s.selected),
                    // Only the band's ground: the context line's words
                    // keep their own colours (task #153).
                    row::Ground::Context => Some(RtStyle {
                        bg: s.context.bg,
                        ..RtStyle::default()
                    }),
                };
                out.push(match band {
                    Some(b) => Line::from(crate::tui::band(line.spans, b, w)),
                    None => line,
                });
            }
        }
    }
    if let Some(line) = more_line(hidden, s, w, unicode) {
        out.push(line);
    }
    out
}

/// How the TASKS rows are laid out in a body `w` cells wide and `height`
/// rows tall (D312). One cell short of the panel, so a deadline does not run
/// into the panel's right rule; the selected title may take at most half the
/// panel, because the neighbours are what the reader is choosing between.
fn tasks_fit(t: &super::model::Tasks, w: usize, height: u16) -> row::Fit {
    let h = height as usize;
    row::Fit {
        width: w.saturating_sub(1),
        cols: t.cols,
        title_lines: (h / 2).max(1),
        context: h >= 3,
        // The group headings already name it.
        project: false,
    }
}

/// `(headings drawn, first row, rows drawn, rows hidden below)` for the list
/// in `height` body rows with the cursor on `at` — the one viewport both
/// [`tasks_body`] and [`tasks_range`] use. The selected row's extra lines
/// come out of the viewport BEFORE it is placed, so a selection near the
/// bottom scrolls far enough to show its whole title and its context.
fn tasks_window(
    t: &super::model::Tasks,
    fit: &row::Fit,
    height: u16,
    at: usize,
) -> (bool, usize, usize, usize) {
    let extra = t
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .nth(at)
        .map_or(0, |task| row::height(&task.row, true, fit) - 1);
    let rows_in = |h: usize| h.saturating_sub(extra).max(1);
    let headings = t.sort != Sort::Touched && height as usize > t.groups.len() * 2;
    if !headings {
        let (start, room, hidden) = window(at, t.total, rows_in(height as usize));
        return (false, start, room, hidden);
    }
    // A heading row for each group the window shows, and only those: set
    // aside for every group, the rows of the groups below the fold stayed
    // blank under `…N more`. Fewer rows never show more groups, so the
    // smallest count that covers the window it leaves is the answer, found
    // by stepping up one at a time (a jump can overshoot it).
    let mut reserved = 1;
    loop {
        let visible_rows = rows_in((height as usize).saturating_sub(reserved));
        let (start, room, hidden) = window(at, t.total, visible_rows);
        if groups_in(t, start, room) <= reserved || reserved >= t.groups.len() {
            return (true, start, room, hidden);
        }
        reserved += 1;
    }
}

/// How many groups have a row in `[start, start + room)`.
fn groups_in(t: &super::model::Tasks, start: usize, room: usize) -> usize {
    let mut first = 0;
    t.groups
        .iter()
        .filter(|g| {
            let (a, b) = (first, first + g.rows.len());
            first = b;
            b > start && a < start + room
        })
        .count()
}

/// The rows the list shows, 1-based and inclusive, at this height with the
/// cursor on `row`: what the narrow rung's closing rule reads as `1–8 of 14`
/// (D313). `(0, 0)` on an empty list. `width` is the body's, because the
/// selected row's height, and so the window, depends on it (D312).
pub fn tasks_range(dash: &Dashboard, width: u16, height: u16, at: usize) -> (usize, usize) {
    let t = &dash.tasks;
    if t.total == 0 {
        return (0, 0);
    }
    let fit = tasks_fit(t, width as usize, height);
    let (_, start, room, _) = tasks_window(t, &fit, height, at);
    (start + 1, start + room)
}

/// `▍ fin-9695 — 5 open · 1 overdue`, the heading over one project's rows.
///
/// The same shape `agenda` gives a day heading, and for the same reason: a
/// group that is not announced is a change of subject the reader has to infer
/// from the rows themselves.
fn group_heading(g: &TaskGroup, s: &Styles, w: usize, unicode: bool) -> Line<'static> {
    let bar = if unicode { "▍" } else { "|" };
    let name = g.project().unwrap_or("(no project)").to_string();
    let mut tail = format!(" — {} open", g.rows.len());
    if g.overdue > 0 {
        tail.push_str(&format!(" · {} overdue", g.overdue));
    }
    Line::from(vec![
        // Two cells of nothing, so the heading starts where the cursor column
        // does and the bar sits above the rail rather than beside it.
        Span::styled("  ".to_string(), s.muted),
        Span::styled(format!("{bar} "), s.muted),
        Span::styled(
            row::cut(&name, w.saturating_sub(row::cells(&tail) + 2), unicode),
            s.project,
        ),
        Span::styled(tail, if g.overdue > 0 { s.overdue } else { s.muted }),
    ])
}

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

fn width_of(spans: &[Span<'static>]) -> usize {
    spans.iter().map(|sp| row::cells(&sp.content)).sum()
}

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

fn projects_body(dash: &Dashboard, ctx: &PanelCtx, cursor: Cursor) -> Vec<Line<'static>> {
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
            format!("…{hidden} more, nothing open")
        } else {
            format!("…{hidden} more")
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
        let tail = " · most urgent";
        out.push(Line::from(vec![
            Span::styled("  ".to_string(), s.muted),
            Span::styled(
                row::cut(name, w.saturating_sub(row::cells(tail) + 2), unicode),
                s.project,
            ),
            Span::styled(tail.to_string(), s.muted),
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

/// The first of `forms` that fits in `w` cells, longest form first; the last,
/// clipped with an ellipsis, when none does.
fn first_fit(forms: Vec<Vec<Span<'static>>>, w: usize, unicode: bool) -> Line<'static> {
    let mut last = Vec::new();
    for f in forms {
        if width_of(&f) <= w {
            return Line::from(f);
        }
        last = f;
    }
    Line::from(clip(last, w, unicode))
}

/// `spans` in at most `w` cells, the one that crosses the edge cut short.
fn clip(spans: Vec<Span<'static>>, w: usize, unicode: bool) -> Vec<Span<'static>> {
    if width_of(&spans) <= w {
        return spans;
    }
    let mut left = w;
    let mut out = Vec::new();
    for sp in spans {
        let sw = row::cells(&sp.content);
        if sw > left {
            out.push(Span::styled(row::cut(&sp.content, left, unicode), sp.style));
            break;
        }
        left -= sw;
        out.push(sp);
    }
    out
}

/// The unit words and joins every chart spells the same way.
fn mid(unicode: bool) -> &'static str {
    if unicode {
        " · "
    } else {
        " - "
    }
}

/// `text` cut to `cells` and padded out to them, so what follows starts at
/// the same column on every row.
fn cell(text: &str, cells: usize, unicode: bool) -> String {
    row::fill(text, cells, unicode)
}

/// A bar's four parts: the space before it, its whole cells, its end, and
/// what is left of its column with a space after it. The whole cells are
/// drawn reversed, which leaves a line of the ground under each
/// ([`charts::bar`]) on a terminal of any kind.
fn bar_spans(
    value: f64,
    top: f64,
    cells: usize,
    ink: RtStyle,
    unicode: bool,
) -> [Span<'static>; 4] {
    let (whole, end, left) = charts::bar(value, top, cells, unicode);
    let solid = if unicode {
        ink.add_modifier(Modifier::REVERSED)
    } else {
        ink
    };
    [
        Span::raw(" "),
        Span::styled(whole, solid),
        Span::styled(end, ink),
        Span::raw(" ".repeat(left + 1)),
    ]
}

/// The longest a bar gets: past this the eye has to travel to its value.
const BAR_MAX: usize = 60;

/// `(name, bar)`: how `free` cells are split between a name column and the
/// bars beside it.
///
/// The name gets the longest of the whole panel, not of the rows on screen, so
/// scrolling moves nothing: up to 24 cells, or whatever is left once the bar
/// has all it wants, and never the third the bar needs to compare anything.
fn name_and_bar<'a>(names: impl Iterator<Item = &'a str>, free: usize) -> (usize, usize) {
    let longest = names.map(row::cells).max().unwrap_or(0);
    let cap = 24.max(free.saturating_sub(BAR_MAX));
    let name = longest
        .min(cap)
        .min(free - free.div_ceil(3))
        .max(1)
        .min(free);
    (name, (free - name).min(BAR_MAX))
}

/// How long the work is going to take, one bar per project (D318).
///
/// The bar and its value are the ESTIMATE of the open work, and nothing else.
/// They were the larger of the estimate and the tracked time, so a bar did
/// not say which of the two it was. A project nobody estimated says so.
fn effort_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height as usize, ctx.unicode());
    let e = &dash.effort;
    if e.by_project.is_empty() {
        return empty("nothing estimated or tracked yet", ctx);
    }
    let sp = |t: String, st: RtStyle| Span::styled(t, st);
    let (est, spent) = (dur_compact(e.est_open_secs), dur_compact(e.tracked_secs));
    // "on it", not "tracked": both numbers are scoped to the OPEN rows, so
    // this is time already spent on the work that REMAINS — not the store's
    // lifetime total, which is what `report.summary` reports and what
    // PROJECTS shows per row.
    let head = |left: &str, on: &str| {
        vec![
            sp(est.clone(), s.strong),
            sp(format!("{left}{}", mid(unicode)), s.muted),
            sp(spent.clone(), s.plain),
            sp(on.to_string(), s.muted),
        ]
    };
    let mut out = vec![first_fit(
        vec![
            head(" est left", " tracked on it"),
            head(" est left", " tracked"),
            head(" left", " spent"),
            vec![sp(est.clone(), s.strong), sp(" est left".into(), s.muted)],
        ],
        w,
        unicode,
    )];

    let value = |est: i64| match est {
        0 => "no est".to_string(),
        n => dur_compact(n),
    };
    // A bar per project, scaled to the biggest — the comparison is between
    // projects, and an absolute scale would draw every row the same length on
    // a store where nothing is estimated in days.
    let rows = &e.by_project;
    let top = rows.iter().map(|r| r.1).max().unwrap_or(0) as f64;
    let val_w = rows
        .iter()
        .map(|r| row::cells(&value(r.1)))
        .max()
        .unwrap_or(0);
    let name_of = |n: &Option<String>| n.clone().unwrap_or_else(|| "(none)".into());
    let names: Vec<String> = rows.iter().map(|r| name_of(&r.0)).collect();
    let free = w.saturating_sub(val_w + 2);
    let (name_w, bar_w) = name_and_bar(names.iter().map(String::as_str), free);
    let room = height.saturating_sub(1);
    let shown = if rows.len() > room && room > 1 {
        room - 1
    } else {
        rows.len().min(room)
    };
    for (r, name) in rows.iter().zip(&names).take(shown) {
        let mut spans = vec![sp(cell(name, name_w, unicode), s.project)];
        spans.extend(bar_spans(r.1 as f64, top, bar_w, s.chart_time, unicode));
        spans.push(sp(
            format!("{:>val_w$}", value(r.1)),
            if r.1 > 0 { s.plain } else { s.muted },
        ));
        out.push(Line::from(spans));
    }
    out.extend(
        (room > 1)
            .then(|| more_line(rows.len() - shown, s, w, unicode))
            .flatten(),
    );
    out
}

/// The BURNDOWN panel: open work as a thick line, its scope as a thin one above
/// it, over a y axis of round values and a time axis (D318, style A). The
/// space between the two is what got done.
///
/// The figures under the plot are the key as well: each is written beside the
/// mark its line is drawn with. Without braille the open work is a solid area
/// (style G).
fn burndown_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height as usize, ctx.unicode());
    let b = &dash.burndown;
    let n = b.series.len();
    let Some(from) = b.known_from.filter(|k| *k < n) else {
        return empty("no tasks yet — the line starts with the first", ctx);
    };
    let sp = |t: String, st: RtStyle| Span::styled(t, st);
    let known = |v: Vec<u32>| -> Vec<Option<u32>> {
        v.into_iter()
            .enumerate()
            .map(|(i, v)| (i >= from).then_some(v))
            .collect()
    };
    let open = known(b.series.iter().map(|p| p.remaining).collect());
    let scope = known(b.scope.clone());
    let (now, whole) = (open[n - 1].unwrap_or(0), scope[n - 1].unwrap_or(0));
    let grown = i64::from(whole) - i64::from(scope[from].unwrap_or(0));
    let done = whole.saturating_sub(now);
    let dots = charts::Dots::of(unicode, ctx.braille);
    let (thick, thin) = dots.keys();
    let m = mid(unicode);
    let num = |n: u32| charts::count(u64::from(n));

    // A partial history drawn without saying so would read as the whole one.
    let clipped = if b.truncated {
        format!("clipped{m}")
    } else {
        String::new()
    };
    let figures = |parts: usize| {
        let mut v = vec![
            sp(clipped.clone(), s.warn),
            sp(thick.into(), s.chart_open),
            sp(" open ".into(), s.muted),
            sp(num(now), s.strong),
        ];
        if parts > 0 {
            v.extend([
                sp("  ".into(), s.muted),
                sp(thin.into(), s.chart_scope),
                sp(" scope ".into(), s.muted),
                sp(num(whole), s.plain),
            ]);
        }
        if parts > 2 && grown != 0 {
            v.push(sp(format!(" {grown:+}"), s.muted));
        }
        if parts > 1 {
            v.push(sp(format!("{m}done {}", num(done)), s.muted));
        }
        v
    };
    let mut foot = first_fit((0..4).rev().map(figures).collect(), w, unicode);
    if height < 2 {
        return vec![foot];
    }

    // The time axis joins the plot's corner, so it costs one row; a panel of
    // three rows spends that row on the plot.
    let dated = height >= 4;
    let rows = height - 1 - usize::from(dated);
    let max = scope.iter().chain(&open).flatten().max().copied();
    let (top, ticks) = charts::axis(max.unwrap_or(0), rows);
    let labels: Vec<(usize, String)> = ticks
        .iter()
        .map(|t| (charts::row_of(*t, top, rows), charts::count(*t)))
        .collect();
    let gutter = labels.iter().map(|l| l.1.len()).max().unwrap_or(1);
    let cols = w.saturating_sub(gutter + 1);
    let mut grid = charts::plot(&open, &scope, top, rows, cols, dots);

    if from > 0 {
        let since = render::calendar_date(b.series[from].date, dash.today);
        let blank = cols * from / (n - 1);
        // On the first day the point is the whole chart, so it says its number.
        let point = (from == n - 1).then_some((now, whole));
        annotate(&mut grid, blank, &since, point);
    }

    let (tick, spine, corner, rule) = if unicode {
        ('┤', '│', '└', "─")
    } else {
        ('+', '|', '+', "-")
    };
    let mut out: Vec<Line<'static>> = Vec::new();
    for (y, row) in grid.iter().enumerate() {
        // The top label wins a row two of them want, on a plot of one row.
        let label = labels.iter().rev().find(|l| l.0 == y);
        let mut spans = vec![
            sp(
                format!("{:>gutter$}", label.map_or("", |l| l.1.as_str())),
                s.muted,
            ),
            sp(
                if label.is_some() { tick } else { spine }.to_string(),
                s.frame,
            ),
        ];
        for run in row.chunk_by(|a, b| a.1 == b.1) {
            let style = match run[0].1 {
                charts::Ink::Open => s.chart_open,
                charts::Ink::Scope => s.chart_scope,
                charts::Ink::Blank | charts::Ink::Note => s.muted,
            };
            spans.push(sp(run.iter().map(|c| c.0).collect(), style));
        }
        out.push(Line::from(spans));
    }
    if dated {
        let start = render::calendar_date(b.series[0].date, dash.today);
        let fixed = gutter + 1;
        let ends = row::cells(&start) + "today".len() + 2;
        let line = w.saturating_sub(fixed + ends);
        out.push(Line::from(if line >= 1 {
            vec![
                sp(format!("{}{corner}", " ".repeat(gutter)), s.frame),
                sp(format!("{start} "), s.muted),
                sp(rule.repeat(line), s.frame),
                sp(" today".into(), s.muted),
            ]
        } else {
            vec![sp(
                format!("{}{corner}{}", " ".repeat(gutter), rule.repeat(cols)),
                s.frame,
            )]
        }));
    }
    // The figures start under the plot when they fit there.
    if foot.width() + gutter < w {
        foot.spans.insert(0, sp(" ".repeat(gutter + 1), s.muted));
    }
    out.push(foot);
    out
}

/// Write on the `blank` columns before the store's first day, where they have
/// the room: why they are blank, in words that hold whatever the point beside
/// them says, and on that first day the point's own numbers, `(open, scope)`,
/// each on the row its mark is on.
fn annotate(
    grid: &mut [Vec<(char, charts::Ink)>],
    blank: usize,
    since: &str,
    point: Option<(u32, u32)>,
) {
    use charts::Ink;
    fn write(grid: &mut [Vec<(char, Ink)>], y: usize, x: usize, text: &str) {
        for (cell, c) in grid[y][x..].iter_mut().zip(text.chars()) {
            *cell = (c, Ink::Note);
        }
    }
    let rows = grid.len();
    let mut taken = Vec::new();
    if let Some((open, scope)) = point {
        let row_of = |ink| {
            grid.iter()
                .position(|r| r.last().is_some_and(|c| c.1 == ink))
        };
        // Where the two share a cell only one of them inked it.
        let (at_open, at_scope) = (row_of(Ink::Open), row_of(Ink::Scope));
        let marks = [
            (at_scope.filter(|_| scope > open), scope, "scope"),
            (at_open.or(at_scope), open, "open"),
        ];
        for (y, n, word) in marks {
            let Some(y) = y else { continue };
            let text = format!("{} {word}", charts::count(u64::from(n)));
            // The mark is the last cell; a space either side of the words.
            if let Some(x) = grid[y].len().checked_sub(text.len() + 2) {
                write(grid, y, x, &text);
                taken.push(y);
            }
        }
    }
    let note = [
        format!("no tasks before {since}"),
        format!("starts {since}"),
    ]
    .into_iter()
    .find(|t| t.len() + 2 < blank);
    // The free row nearest the middle.
    let free = (0..rows)
        .filter(|y| !taken.contains(y))
        .min_by_key(|y| y.abs_diff(rows / 2));
    if let (Some(note), Some(y)) = (note, free) {
        write(grid, y, (blank - note.len()) / 2, &note);
    }
}

/// One stat tile: what it counts, the figure, how it moved, and its days.
struct Tile {
    label: &'static [&'static str],
    figure: String,
    /// How the figure moved, longest spelling first; the first that fits is
    /// drawn, and none is when the tile only has room for the figure.
    delta: Vec<String>,
    delta_style: RtStyle,
    days: Vec<Option<f64>>,
    /// The figure is over all of `days`, so they are drawn all or not at all:
    /// a part of them would not add up to it. Otherwise the latest that fit.
    whole: bool,
    ink: RtStyle,
}

impl Tile {
    fn label(&self, w: usize) -> &'static str {
        let fits = |l: &&&str| row::cells(l) <= w;
        self.label
            .iter()
            .find(fits)
            .or(self.label.last())
            .copied()
            .unwrap_or("")
    }

    fn delta(&self, w: usize) -> &str {
        let used = row::cells(&self.figure) + 1;
        self.delta
            .iter()
            .find(|d| used + row::cells(d) <= w)
            .map_or("", String::as_str)
    }

    /// The days, exactly `w` cells.
    fn spark(&self, w: usize, unicode: bool) -> Span<'static> {
        let days = match self.whole && self.days.len() > w {
            true => &[][..],
            false => &self.days[..],
        };
        Span::styled(charts::spark(days, w, unicode), self.ink)
    }

    /// The figure and its delta, exactly `w` cells.
    fn value(&self, w: usize, s: &Styles, unicode: bool) -> Vec<Span<'static>> {
        let delta = self.delta(w);
        let figure = row::cut(&self.figure, w, unicode);
        let used = row::cells(&figure) + usize::from(!delta.is_empty()) + row::cells(delta);
        vec![
            Span::styled(figure, s.strong),
            Span::styled(
                format!("{}{delta}", if delta.is_empty() { "" } else { " " }),
                self.delta_style,
            ),
            Span::raw(" ".repeat(w.saturating_sub(used))),
        ]
    }
}

/// A length of time in days, as a tile spells it: `45m`, `19h`, `3.2d`, `47d`.
fn span_of(days: f64) -> String {
    let minutes = (days * 1440.0).round();
    if minutes < 60.0 {
        format!("{minutes:.0}m")
    } else if days < 1.0 {
        format!("{:.0}h", (days * 24.0).round())
    } else if days < 10.0 {
        format!("{days:.1}d")
    } else {
        format!("{}d", charts::count(days.round() as u64))
    }
}

fn pulse_tiles(dash: &Dashboard, s: &Styles, unicode: bool) -> [Tile; 3] {
    let p = &dash.pulse;
    let (up, down) = if unicode { ("↑", "↓") } else { ("+", "-") };
    let arrow = |rising: bool| if rising { up } else { down };
    let gap = if unicode { " " } else { "" };
    let floats = |v: &[Option<u32>]| v.iter().map(|n| n.map(f64::from)).collect::<Vec<_>>();

    let week = p.done[0];
    let (delta, delta_style) = match p.done_before {
        None => (vec!["first weeks".into()], s.muted),
        Some(was) if was == week => (vec!["same as before".into(), "same".into()], s.muted),
        Some(0) => (vec!["none before".into()], s.muted),
        Some(was) => {
            let rising = week > was;
            let pct = (week.abs_diff(was) as f64 / was as f64 * 100.0).round() as u64;
            let pct = if pct > 999 {
                ">999%".to_string()
            } else {
                format!("{pct}%")
            };
            let a = arrow(rising);
            (
                vec![
                    format!("{a}{gap}{pct} on the week before"),
                    format!("{a}{gap}{pct}"),
                    format!("{a}{pct}"),
                    a.to_string(),
                ],
                if rising { s.chart_done } else { s.muted },
            )
        }
    };
    let done = Tile {
        label: &["DONE 7d", "DONE"],
        figure: charts::count(week as u64),
        delta,
        delta_style,
        days: floats(&p.done_days),
        whole: true,
        ink: s.chart_done,
    };

    let mut last = p.open_days.iter().rev().copied();
    let delta = match (last.next().flatten(), last.next().flatten()) {
        (Some(now), Some(was)) if now == was => vec!["no change today".into(), "steady".into()],
        (Some(now), Some(was)) => {
            let by = i64::from(now) - i64::from(was);
            vec![format!("{by:+} today"), format!("{by:+}")]
        }
        _ => vec!["first day".into()],
    };
    let open = Tile {
        label: &["OPEN"],
        figure: charts::count(dash.status.open as u64),
        delta,
        delta_style: s.muted,
        days: floats(&p.open_days),
        whole: false,
        ink: s.chart_open,
    };

    // The trend compares the fortnight against the whole history, which is
    // the comparison a reader is making anyway — "is this getting faster" has
    // no answer from one number.
    let (figure, delta, delta_style) = match (p.cycle_days, p.cycle_days_recent) {
        (Some(all), Some(recent)) => {
            // Work finished in the fortnight only: there is no "before" yet.
            let first = !p.cycle_earlier;
            let (word, mark, style) = if first {
                ("first weeks", "", s.muted)
            } else if recent < all * 0.9 {
                ("faster", down, s.active)
            } else if recent > all * 1.1 {
                ("slower", up, s.warn)
            } else {
                ("steady", "flat", s.muted)
            };
            (
                span_of(recent),
                if first {
                    vec![word.to_string()]
                } else {
                    vec![
                        format!("{word}, was {}", span_of(all)),
                        word.to_string(),
                        mark.to_string(),
                    ]
                },
                style,
            )
        }
        // The label says 14 days, so a fortnight without a finished task has
        // no figure: the older median is named as what it is.
        (Some(all), None) => (
            "-".to_string(),
            vec![
                format!("none in 14d, was {}", span_of(all)),
                "none in 14d".into(),
                "none".into(),
            ],
            s.muted,
        ),
        _ => ("-".to_string(), vec!["none done".into()], s.muted),
    };
    let cycle = Tile {
        label: &["CYCLE median 14d", "CYCLE 14d", "CYCLE"],
        figure,
        delta,
        delta_style,
        days: p.cycle_by_pair.clone(),
        whole: true,
        ink: s.chart_time,
    };
    [done, open, cycle]
}

/// The narrowest a tile gets before the three stand under one another.
const TILE_MIN: usize = 7;

/// The PULSE panel: how the work is MOVING, where the list says what it is.
///
/// Three stat tiles side by side (D318, style E): done, open and cycle time,
/// each a figure, how it moved, and its days in one row of eighth blocks: the
/// seven the first counts, the burndown's window for the second, and the third's
/// fourteen in pairs. Then the facts that are not a series, while
/// there are rows for them. Too narrow or too low for tiles, each is a line.
fn pulse_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height as usize, ctx.unicode());
    let tiles = pulse_tiles(dash, s, unicode);
    let mut out: Vec<Line<'static>> = Vec::new();
    // Two seams, one cell each, with a space either side when there is room.
    let pad = if w >= 3 * (TILE_MIN + 1) + 6 { " " } else { "" };
    let seams = 2 * (1 + 2 * pad.len());
    let tw = w.saturating_sub(seams) / 3;
    if tw >= TILE_MIN && height >= 3 {
        let bar = if unicode { "│" } else { "|" };
        for row in 0..3 {
            let mut spans = Vec::new();
            for (i, t) in tiles.iter().enumerate() {
                if i > 0 {
                    spans.push(Span::styled(format!("{pad}{bar}{pad}"), s.frame));
                }
                spans.extend(match row {
                    0 => vec![Span::styled(cell(t.label(tw), tw, unicode), s.muted)],
                    1 => t.value(tw, s, unicode),
                    _ => vec![t.spark(tw, unicode)],
                });
            }
            out.push(Line::from(spans));
        }
    } else {
        let label_w = 6.min(w);
        let value_w = w.saturating_sub(label_w).min(12);
        let spark_w = w.saturating_sub(label_w + value_w + 1);
        for t in &tiles {
            let mut spans = vec![Span::styled(
                cell(t.label(label_w - 1), label_w, unicode),
                s.muted,
            )];
            spans.extend(t.value(value_w, s, unicode));
            spans.push(Span::raw(" ".repeat(usize::from(spark_w > 0))));
            spans.push(t.spark(spark_w, unicode));
            out.push(Line::from(spans));
        }
    }
    let facts = pulse_facts(dash, s, w, unicode);
    if height > out.len() + facts.len() {
        out.push(Line::default());
    }
    out.extend(facts);
    out
}

/// What the tiles do not carry: what has been left lying, whether the pile
/// grows, and the longer counts. Every line comes in forms from the sentence
/// down to the bare figures, and the first that fits is drawn: labels go
/// before values do (D313).
fn pulse_facts(dash: &Dashboard, s: &Styles, w: usize, unicode: bool) -> Vec<Line<'static>> {
    if dash.activity.since.is_none() {
        return Vec::new();
    }
    let p = &dash.pulse;
    let m = mid(unicode);
    let span = |t: String, st: RtStyle| Span::styled(t, st);
    let mut out = Vec::new();
    if let Some((id, age)) = p.oldest {
        let head = |label: &str| {
            vec![
                span(label.to_string(), s.muted),
                span(format!("#{id}"), s.accent),
                span(format!(" {age}d"), s.muted),
            ]
        };
        let ge = if unicode { "≥" } else { ">=" };
        let with = |label: &str, tail: String| {
            let mut v = head(label);
            v.push(span(tail, s.warn));
            v
        };
        let n = p.untouched;
        let forms = if n > 0 {
            vec![
                with("oldest ", format!("{m}{n} untouched {ge}14d")),
                with("oldest ", format!("{m}{n} idle {ge}14d")),
                with("", format!("{m}{n} idle {ge}14d")),
                with("", format!("{m}{n} idle")),
                head("oldest "),
                head(""),
            ]
        } else {
            vec![head("oldest "), head("")]
        };
        out.push(first_fit(forms, w, unicode));
    }
    // Growing is the state worth colouring: a backlog that is shrinking needs
    // no attention drawn to it.
    let (figure, style) = match p.churn {
        0 => ("flat".to_string(), s.muted),
        n => (format!("{n:+}"), if n > 0 { s.warn } else { s.active }),
    };
    let days = dash.burndown.days;
    let backlog = |tail: String| {
        vec![
            span("backlog ".into(), s.muted),
            span(figure.clone(), style),
            span(tail, s.muted),
        ]
    };
    out.push(first_fit(
        vec![
            backlog(format!(" over the last {days} days")),
            backlog(format!(" in {days}d")),
            backlog(String::new()),
        ],
        w,
        unicode,
    ));
    let [_, d14, d30] = p.done;
    out.push(first_fit(
        vec![
            vec![
                span("done ".into(), s.muted),
                span(d14.to_string(), s.plain),
                span(format!(" in 14d{m}"), s.muted),
                span(d30.to_string(), s.plain),
                span(" in 30d".into(), s.muted),
            ],
            vec![
                span("done ".into(), s.muted),
                span(format!("{d14}/{d30}"), s.plain),
                span(" 14/30d".into(), s.muted),
            ],
            vec![
                span(format!("{d14}/{d30}"), s.plain),
                span(" done".into(), s.muted),
            ],
        ],
        w,
        unicode,
    ));
    out
}

/// How a day on the heatmap is drawn. Nothing done is a dot; work is a square
/// in the ramp's colour where the terminal keeps the steps apart, else a glyph
/// of its own per step, so no step rests on a colour nobody can see (D318).
struct Heat {
    colour: Option<[RtStyle; 4]>,
    unicode: bool,
    muted: RtStyle,
    done: RtStyle,
}

impl Heat {
    fn of(ctx: &PanelCtx) -> Self {
        let steps = if ctx.unicode() {
            ctx.theme.heat(ctx.caps.depth)
        } else {
            None
        };
        Heat {
            colour: steps.map(|h| h.map(|st| rt_style(st, ctx.caps))),
            unicode: ctx.unicode(),
            muted: ctx.s.muted,
            done: ctx.s.chart_done,
        }
    }

    fn step(&self, step: usize) -> Span<'static> {
        if let (Some(c), 1..) = (&self.colour, step) {
            return Span::styled("■", c[step - 1]);
        }
        let glyphs = if self.unicode {
            ["·", "░", "▒", "▓", "█"]
        } else {
            [".", ":", "+", "*", "#"]
        };
        Span::styled(glyphs[step], if step == 0 { self.muted } else { self.done })
    }
}

/// The ACTIVITY panel: tasks done per day as a calendar (D318, style F).
///
/// A column is a week and a row a weekday, newest week on the right, as many
/// weeks as fit up to a year. Below seven rows a calendar has no room for its
/// weekdays, so each row is a run of days instead, two weeks or more, led by
/// the date it starts on. A day before the store's first task is left blank:
/// nothing was recorded, which is not a day of nothing done.
fn activity_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height as usize, ctx.unicode());
    let a = &dash.activity;
    let Some(since) = a.since else {
        return empty("nothing done yet — finished tasks show here", ctx);
    };
    let today = dash.today;
    let first_age = model::Activity::age(today, since);
    if a.done.iter().all(|n| *n == 0) {
        let since = if first_age < model::ACTIVITY_DAYS as i64 {
            format!("since {}", render::calendar_date(since, today))
        } else {
            "in a year".to_string()
        };
        return empty(
            &format!("nothing done {since} — finished tasks show here"),
            ctx,
        );
    }
    let heat = Heat::of(ctx);
    let weekday = today.weekday().to_monday_zero_offset() as i64;
    // `None` for a day to come or one before the record.
    let count = |ago: i64| -> Option<u32> {
        (0..=first_age)
            .contains(&ago)
            .then(|| a.done.get(ago as usize).copied())
            .flatten()
    };
    let date = |ago: i64| today.saturating_sub(ago.days());
    let day = |ago: i64, top: u32| match count(ago) {
        Some(n) => heat.step(charts::heat_step(n, top)),
        None => Span::raw(" "),
    };

    let calendar = height >= 7 && w >= 24;
    let side = calendar && height < 9;
    // A strip's date gives way to its days: a week is thirteen cells.
    let lead = match (calendar, w) {
        (true, _) => 4,
        (false, 20..) => 7,
        (false, _) => 0,
    };
    // The key beside the days, and what they add up to where that fits too.
    let per_side = match (side, w) {
        (false, _) => 0,
        (true, ..40) => 8,
        (true, _) => 11,
    };
    let cells = w.saturating_sub(lead + per_side).div_ceil(2);
    let most = model::ACTIVITY_DAYS / 7;
    // The first day on screen, as days ago. Both arrangements start on a
    // Monday and end on the Sunday of this week.
    let rows = height.saturating_sub(1).max(1);
    let per_row = (cells / 7).max(1);
    // A year where it was recorded, and half a year at least: a wide panel
    // over a young store would be mostly a blank it has nothing to say about.
    let known = a.weeks(today);
    let weeks = if calendar {
        cells.min(most).min(known.max(26))
    } else {
        // No row of nothing but days before the record.
        (per_row * rows)
            .min(most)
            .min(known.next_multiple_of(per_row))
    };
    let oldest = weekday + 7 * (weeks as i64 - 1);
    let on_screen = (0..=oldest).filter_map(count);
    let top = charts::heat_top(on_screen.clone());
    let total: u64 = on_screen.clone().map(u64::from).sum();
    let best = on_screen.max().unwrap_or(0);

    let mut out: Vec<Line<'static>> = Vec::new();
    if calendar {
        if height >= 8 {
            out.push(Line::from(Span::styled(
                format!(
                    "{}{}",
                    " ".repeat(lead),
                    months(weeks, w - lead, oldest, &date)
                ),
                s.muted,
            )));
        }
        const DAYS: [&str; 7] = ["Mon", "", "Wed", "", "Fri", "", "Sun"];
        const KEY: [&str; 5] = ["more", "", "", "", "less"];
        for (r, name) in DAYS.iter().enumerate() {
            let mut spans = vec![Span::styled(cell(name, lead, unicode), s.muted)];
            for c in 0..weeks as i64 {
                if c > 0 {
                    spans.push(Span::raw(" "));
                }
                spans.push(day(oldest - 7 * c - r as i64, top));
            }
            if let Some(word) = KEY.get(r.wrapping_sub(1)).filter(|_| side) {
                spans.push(Span::styled(format!("  {word:<4} "), s.muted));
                spans.push(heat.step(5 - r));
            }
            if r == 6 && per_side == 11 {
                let text = format!("  {} done", charts::count(total));
                spans.push(Span::styled(text, s.muted));
            }
            out.push(Line::from(spans));
        }
    } else {
        for r in 0..weeks.div_ceil(per_row) {
            let start = oldest - (7 * per_row * r) as i64;
            let label = render::calendar_date(date(start), today);
            let label = if lead == 7 { label } else { String::new() };
            let mut spans = vec![Span::styled(cell(&label, lead, unicode), s.muted)];
            for i in 0..(7 * per_row) as i64 {
                if i > 0 {
                    spans.push(Span::raw(" "));
                }
                spans.push(day(start - i, top));
            }
            out.push(Line::from(spans));
        }
    }
    if side || out.len() >= height {
        return out;
    }

    let m = mid(unicode);
    let legend = |tail: String| {
        let mut v = vec![Span::styled(cell("", lead, unicode) + "less ", s.muted)];
        for i in 0..5 {
            v.push(heat.step(i));
            v.push(Span::raw(" "));
        }
        v.push(Span::styled(format!("more{tail}"), s.muted));
        v
    };
    let total = charts::count(total);
    let when = if first_age < oldest {
        format!("since {}", render::calendar_date(since, today))
    } else {
        format!("in {weeks} weeks")
    };
    let bare: Vec<Span<'static>> = legend(String::new())
        .into_iter()
        .enumerate()
        .map(|(i, sp)| {
            if i == 0 {
                Span::styled("less ", s.muted)
            } else {
                sp
            }
        })
        .collect();
    out.push(first_fit(
        vec![
            legend(format!("{m}{total} done {when}{m}most in a day {best}")),
            legend(format!("{m}{total} done {when}")),
            legend(format!("{m}{total} done")),
            legend(String::new()),
            bare,
        ],
        w,
        unicode,
    ));
    out
}

/// The month names over the calendar's columns, each at the first week that
/// starts in it. A name that would run into the next, or past `room`, is left
/// out: only the month cut off at either edge can.
fn months(weeks: usize, room: usize, oldest: i64, date: &dyn Fn(i64) -> Date) -> String {
    let month = |c: usize| date(oldest - 7 * c as i64).month();
    let starts: Vec<usize> = (0..weeks)
        .filter(|c| *c == 0 || month(*c) != month(c - 1))
        .collect();
    let mut out = String::new();
    for (i, c) in starts.iter().enumerate() {
        let next = starts.get(i + 1).map_or(room + 1, |n| n * 2);
        if c * 2 + 3 >= next {
            continue;
        }
        out.push_str(&" ".repeat(c * 2 - out.len()));
        out.push_str(tasqx_core::datetime::month_abbrev(month(*c)).unwrap_or(""));
    }
    out
}

fn tokens_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height, ctx.unicode());
    let rows = &dash.tokens.rows;
    if rows.is_empty() {
        return empty("no token spend attributed yet", ctx);
    }
    let height = height as usize;
    // The four buckets, never summed into one number and never priced (D48),
    // on as many lines as they need: cut, the line would lose the two a
    // reader pays most for.
    let mut legend: Vec<String> = Vec::new();
    for (i, (_, short, _)) in tokens::BUCKETS.iter().enumerate() {
        let part = format!("{short} {}", tokens::compact(dash.tokens.totals[i]));
        match legend.last_mut() {
            Some(l) if row::cells(l) + 3 + row::cells(&part) <= w || height < 4 => {
                l.push_str(mid(unicode));
                l.push_str(&part);
            }
            _ => legend.push(part),
        }
    }
    let visible = height.saturating_sub(legend.len()).max(1);
    let mut out: Vec<Line<'static>> = rows
        .iter()
        .take(visible)
        .map(|r| {
            let name = r.name().unwrap_or("(none)");
            let total = tokens::compact(r.total());
            Line::from(Span::styled(split_row(name, &total, w, unicode), s.project))
        })
        .collect();
    out.extend(
        legend
            .iter()
            .map(|l| Line::from(Span::styled(row::cut(l, w, unicode), s.muted))),
    );
    out
}

/// The header line's spans.
///
/// Names no project (#200/D62). Every count here is STORE-WIDE, and the bar
/// used to set the default project's name beside them — `tasqx work · 5 open`
/// on a store with more than one project, while the PROJECTS panel eight
/// lines below, built from the same snapshot, gave `work` a different `open`.
/// Nothing was miscounted; the line simply put a name next to numbers that
/// were not its, with no way for a reader to tell which half to believe. The
/// default project is still marked — the `*` `project.list` already spends on
/// it — in the PROJECTS panel, which is the one place a project name and a
/// project's own counts are the same row. A header scope strip that makes the
/// counts follow a chosen project is D62's fuller fix and is not this one.
///
/// `done/week` is PULSE's seven days (D318): the tile under it says the same.
pub fn status_line(dash: &Dashboard, width: u16, theme: &Theme, caps: &Caps) -> Vec<Span<'static>> {
    let bar = &dash.status;
    let s = styles(theme, caps);
    let header = rt_style(theme.role("header"), caps);
    let mut spans = vec![Span::styled("tasqx".to_string(), header)];
    let sep = || Span::styled(" · ".to_string(), s.muted);

    // Zero counts stay legible rather than turning invisible: colour is
    // emphasis here, never the only channel.
    spans.push(sep());
    // Named, not left plain: the line is drawn over the frame's rule, and a
    // word with no colour would take the rule's (task #153).
    spans.push(Span::styled(format!("{} open", bar.open), s.muted));
    let mut budget = width as usize;
    for sp in &spans {
        budget = budget.saturating_sub(row::cells(&sp.content));
    }
    // Narrow terminals drop the tail fields rather than truncating mid-word.
    let extras: [(String, RtStyle); 5] = [
        (
            format!("{} active", bar.active),
            if bar.active > 0 { s.active } else { s.muted },
        ),
        (
            format!("{} overdue", bar.overdue),
            if bar.overdue > 0 { s.overdue } else { s.muted },
        ),
        (
            format!("{} blocked", bar.blocked),
            if bar.blocked > 0 { s.warn } else { s.muted },
        ),
        (
            format!("{} triage", bar.triage),
            if bar.triage > 0 { s.warn } else { s.muted },
        ),
        (format!("{} done/week", dash.pulse.done[0]), s.muted),
    ];
    for (text, style) in extras {
        let need = row::cells(&text) + 3;
        if need > budget {
            break;
        }
        budget -= need;
        spans.push(sep());
        spans.push(Span::styled(text, style));
    }
    spans
}
