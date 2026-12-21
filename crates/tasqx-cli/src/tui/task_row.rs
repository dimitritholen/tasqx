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

use jiff::Timestamp;
use ratatui::buffer::CellWidth;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use serde_json::Value;
use tasqx_core::markdown::dur_compact;
use unicode_segmentation::UnicodeSegmentation;

use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::rt_style;

/// Cells between the ID column and the title.
const ID_GAP: usize = 3;
/// Cells between the title and the right edge.
const EDGE_GAP: usize = 2;
/// The cursor cell: the marker and a space.
const CURSOR: usize = 2;
/// The narrowest title worth drawing before the edge gives way.
const MIN_TITLE: usize = 8;
/// The widest project column; a longer name is cut.
const MAX_PROJECT: usize = 16;

/// The one fact the right edge carries, most urgent first: a running clock
/// outranks a blocker (the reader is working on it now), a blocker outranks a
/// deadline (nothing can be done about the date until it clears), and an
/// overdue deadline says so in words, because a past date in a grey column is
/// the one the eye skips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Nothing,
    Due(String),
    Overdue,
    Blocked,
    /// Seconds this run has been going: the active session, never the
    /// stored tracked total (D312).
    Running(i64),
}

impl Edge {
    /// The words, in the glyph the terminal can draw. The running mark is
    /// the rail's (`▶`, `*` without Unicode, terminal-style.md §4); `!` and
    /// the words keep overdue and blocked apart from it in monochrome.
    pub(crate) fn text(&self, unicode: bool) -> String {
        match self {
            Edge::Nothing => String::new(),
            Edge::Due(d) => d.clone(),
            Edge::Overdue => "! overdue".to_string(),
            Edge::Blocked => "blocked".to_string(),
            Edge::Running(secs) => {
                format!("{} {}", if unicode { "▶" } else { "*" }, dur_compact(*secs))
            }
        }
    }

    fn width(&self) -> usize {
        // The running glyph is one cell either way, so the width does not
        // depend on the terminal.
        cells(&self.text(false))
    }
}

/// What a task row shows, read once when the list is built rather than on
/// every frame: the screen's instant is fixed for the life of the list, so
/// the due words and the running clock are too.
#[derive(Clone, Debug)]
pub(crate) struct Facts {
    pub short_id: i64,
    title: String,
    priority: Option<String>,
    urgency: f64,
    estimate: Option<String>,
    tags: Vec<String>,
    project: Option<String>,
    /// `due_cell`'s words, for the context line of a task whose edge is
    /// taken by something more urgent than its date.
    due: Option<String>,
    blocked: bool,
    /// When this run started, in UTC, `11:48`.
    since: Option<String>,
    /// When this run began, kept so a redraw can measure it again.
    started: Option<Timestamp>,
    edge: Edge,
}

impl Facts {
    /// The facts of one `task.list` / `task.get` row at `now`. Every string
    /// goes through the shared sanitiser here, as `pick::Row` and the
    /// dashboard model do with theirs (D19).
    pub(crate) fn from_json(v: &Value, now: Timestamp) -> Self {
        let text = |key: &str| v.get(key).and_then(Value::as_str);
        let ts = |key: &str| text(key).and_then(|s| s.parse::<Timestamp>().ok());
        let status = text("status").unwrap_or("");
        let open = render::status_is_open(status);
        let due = ts("due");
        // Core's one definition of overdue (D131), and a proposal in triage
        // is never late: nobody has agreed to its date (D238). The same rule
        // `dashboard::model::Task::is_overdue` applies.
        let overdue = open
            && status != tasqx_core::types::Status::Triage.as_str()
            && due.is_some_and(|d| tasqx_core::filter::overdue_at(d, now));
        let blocked = v.get("blocked").and_then(Value::as_bool).unwrap_or(false);
        let since = ts("active_since");
        let due_words = due.map(|d| render::due_cell(d, now));
        let edge = match (since, blocked, overdue, &due_words) {
            // The clock of THIS run: `now` less the moment it started. The
            // row's `tracked` already holds earlier runs and the open one
            // up to the read (D166), so it answers a different question —
            // and a task started for the first time at 11:48 has tracked
            // nothing before it, yet reads 12m at 12:00.
            (Some(s), ..) => Edge::Running(run_secs(s, now)),
            (None, true, ..) => Edge::Blocked,
            (None, false, true, _) => Edge::Overdue,
            (None, false, false, Some(d)) => Edge::Due(d.clone()),
            _ => Edge::Nothing,
        };
        Facts {
            short_id: v.get("short_id").and_then(Value::as_i64).unwrap_or(0),
            title: render::san(text("title").unwrap_or("")),
            priority: text("priority").map(render::san),
            urgency: v.get("urgency").and_then(Value::as_f64).unwrap_or(0.0),
            estimate: text("estimate")
                .and_then(tasqx_core::datetime::duration_secs)
                .map(dur_compact),
            tags: v
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(render::san)
                        .collect()
                })
                .unwrap_or_default(),
            project: text("project").map(render::san),
            due: due_words,
            blocked,
            started: since,
            since: since.map(|s| {
                let t = s.to_zoned(jiff::tz::TimeZone::UTC).time();
                format!("{:02}:{:02}", t.hour(), t.minute())
            }),
            edge,
        }
    }

    /// The running clock measured again at `now`, from the run's persisted
    /// start: what a screen that redraws without re-reading the store calls
    /// once per frame, so the clock moves while the rows stay as they were
    /// read.
    pub(crate) fn retime(&mut self, now: Timestamp) {
        if let Some(s) = self.started {
            self.edge = Edge::Running(run_secs(s, now));
        }
    }

    #[cfg(test)]
    pub(crate) fn edge(&self) -> &Edge {
        &self.edge
    }
}

/// Seconds from `start` to `now`: none, rather than a negative span, when a
/// pinned or skewed clock reads earlier than the start.
fn run_secs(start: Timestamp, now: Timestamp) -> i64 {
    (now.as_second() - start.as_second()).max(0)
}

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

/// Which ground a drawn line takes: the caller lays it, because the
/// dashboard builds lines and `pick` paints cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ground {
    Plain,
    /// The selected task's title lines (`surface.selected`).
    Selected,
    /// The selected task's context line (`surface.context`).
    Context,
}

/// The colours of a row's signals on one ground: the canvas, or the
/// selected task's context band (task #153).
struct Signals {
    /// The words with no signal of their own: `muted` on the canvas, the
    /// band's own words on it.
    plain: Style,
    /// One style per urgency band, quiet first, read as
    /// [`Theme::ramp_band`] reads them; empty when the theme has no ramp.
    ramp: Vec<Style>,
    tag: Style,
}

impl Signals {
    fn of(theme: &Theme, caps: &Caps, band: Option<&str>) -> Self {
        // A theme that paints no band draws the line on the canvas.
        let band = band.filter(|b| theme.role(b).bg.is_some());
        let role = |r: &str| {
            rt_style(
                match band {
                    Some(b) => theme.role_on(r, b),
                    None => theme.role(r),
                },
                caps,
            )
        };
        let bands = theme.ramp().len();
        let ramp = (0..bands)
            .map(|i| {
                let t = i as f64 / (bands - 1).max(1) as f64;
                rt_style(
                    match band {
                        Some(b) => theme.ramp_on(t, b),
                        None => theme.ramp_style(t),
                    },
                    caps,
                )
            })
            .collect();
        Signals {
            plain: match band {
                Some(b) => rt_style(theme.role(b), caps),
                None => role("muted"),
            },
            ramp,
            tag: role("tag"),
        }
    }

    /// The urgency band's style, as `list`'s gauge is coloured: urgency 12
    /// (`urgency::DUE_WEIGHT`) is the top of the scale.
    fn urgency(&self, u: f64) -> Style {
        let Some(last) = self.ramp.len().checked_sub(1) else {
            return self.plain;
        };
        let t = (u / tasqx_core::urgency::DUE_WEIGHT).clamp(0.0, 1.0);
        self.ramp[((t * last as f64).floor() as usize).min(last)]
    }
}

/// The roles a row reads, resolved once per frame.
pub(crate) struct Look {
    muted: Style,
    accent: Style,
    /// `priority.H`, `priority.M` and `priority.L`, for the letter.
    priority: [Style; 3],
    /// The signals on the canvas, and on the selected task's context band.
    canvas: Signals,
    band: Signals,
    /// The selected title: accent and bold, so the row is marked by more
    /// than the glyph where colour is gone (`NO_COLOR`, `mono`), the way
    /// `list`'s cursor row was (D124). Plain on a terminal with no escapes.
    chosen: Style,
    plain: Style,
    warn: Style,
    overdue: Style,
    running: Style,
    project: Style,
}

impl Look {
    pub(crate) fn of(theme: &Theme, caps: &Caps) -> Self {
        let role = |r: &str| rt_style(theme.role(r), caps);
        let accent = role("accent");
        Look {
            muted: role("muted"),
            accent,
            priority: [role("priority.H"), role("priority.M"), role("priority.L")],
            chosen: if caps.ansi {
                accent.add_modifier(ratatui::style::Modifier::BOLD)
            } else {
                accent
            },
            plain: Style::default(),
            warn: role("warn"),
            overdue: role("overdue"),
            running: role("timer.active"),
            project: role("project"),
            canvas: Signals::of(theme, caps, None),
            band: Signals::of(theme, caps, Some("surface.context")),
        }
    }

    fn priority(&self, letter: Option<&str>) -> Style {
        match letter {
            Some("H") => self.priority[0],
            Some("M") => self.priority[1],
            Some("L") => self.priority[2],
            _ => self.plain,
        }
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
    /// The title column's width, and whether the edge column is drawn. The
    /// edge gives way only when keeping it would leave the title less than
    /// [`MIN_TITLE`] cells: past that, the row is a deadline with no task.
    fn title_w(&self) -> (usize, bool) {
        let lead = CURSOR + self.cols.id_w + ID_GAP;
        let rest = self.width.saturating_sub(lead);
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

/// One grapheme's cells, as the buffer draws it: ratatui's own measure
/// (`CellWidth`), and none for a cluster holding a control character, which
/// `Buffer::set_stringn` drops.
///
/// Every width on this row comes from here rather than from measuring a
/// whole string, because the two disagree: `unicode-width` reads lam–alef
/// (لا) as one ligature cell across the pair, while the buffer draws its two
/// clusters in two. A row padded by the whole-string answer ran past its edge
/// and lost the end of its title.
fn grapheme_cells(g: &str) -> usize {
    if g.contains(char::is_control) {
        0
    } else {
        usize::from(g.cell_width())
    }
}

/// `s`'s cells, as the buffer draws it.
pub(crate) fn cells(s: &str) -> usize {
    if s.is_ascii() {
        return s.bytes().filter(|b| !b.is_ascii_control()).count();
    }
    s.graphemes(true).map(grapheme_cells).sum()
}

/// The longest head of `s` within `w` cells, and the cells it takes. Walks
/// no further than the first cluster that does not fit.
pub(crate) fn head(s: &str, w: usize) -> (&str, usize) {
    let mut used = 0;
    for (i, g) in s.grapheme_indices(true) {
        let gw = grapheme_cells(g);
        if used + gw > w {
            return (&s[..i], used);
        }
        used += gw;
    }
    (s, used)
}

/// `s` in at most `w` cells, an ellipsis standing for what was cut: `…`, or
/// `...` in ASCII, itself cut below its own width.
pub(crate) fn cut(s: &str, w: usize, unicode: bool) -> String {
    let (whole, _) = head(s, w);
    if whole.len() == s.len() {
        return s.to_string();
    }
    let (mark, mark_w) = head(if unicode { "…" } else { "..." }, w);
    let (kept, _) = head(s, w - mark_w);
    format!("{kept}{mark}")
}

/// [`cut`] from the other side: the END of `s` in at most `w` cells, the
/// ellipsis standing for the head that was dropped. A search line keeps the
/// end the reader is typing at.
pub(crate) fn cut_head(s: &str, w: usize, unicode: bool) -> String {
    let (whole, _) = head(s, w);
    if whole.len() == s.len() {
        return s.to_string();
    }
    let (mark, mark_w) = head(if unicode { "…" } else { "..." }, w);
    let mut used = mark_w;
    let mut from = s.len();
    for (i, g) in s.grapheme_indices(true).rev() {
        used += grapheme_cells(g);
        if used > w {
            break;
        }
        from = i;
    }
    format!("{mark}{}", &s[from..])
}

/// `s` cut to `w` cells and padded out to exactly `w`.
pub(crate) fn fill(s: &str, w: usize, unicode: bool) -> String {
    let mut out = cut(s, w, unicode);
    out.push_str(&" ".repeat(w.saturating_sub(cells(&out))));
    out
}

/// The title cut into at most `max` lines of `w` cells: words where they fit,
/// a word wider than the line broken on a grapheme boundary (a title in a
/// script without spaces is one "word"), and the last line ellipsized when
/// text is left over.
///
/// A word is a run of grapheme clusters between clusters that are nothing but
/// white space. Split on clusters, not on characters, because a space can
/// carry a combining mark (U+0020 U+0301 is one cluster, drawn in one cell):
/// `split_whitespace` cut the mark off, and alone at the start of a line it is
/// a zero-width cluster the buffer drops.
pub(crate) fn title_lines(title: &str, w: usize, max: usize, unicode: bool) -> Vec<String> {
    wrap(title, w, max, unicode).0
}

/// [`title_lines`], and how many grapheme clusters the walk read: the bound
/// a test holds it to.
///
/// One walk over the clusters, which stops at the last line it may show. A
/// word is looked ahead at no further than a line can hold, so finding out
/// that it is too wide costs a line, not the word: a 200,000-character title
/// costs what its first few lines cost.
fn wrap(title: &str, w: usize, max: usize, unicode: bool) -> (Vec<String>, usize) {
    let w = w.max(1);
    let max = max.max(1);
    let blank = |g: &str| g.chars().all(char::is_whitespace);
    let mut read = 0;
    let mut clusters = title.grapheme_indices(true);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    let mut more = false;
    'walk: loop {
        // The next word's first cluster, past any white space.
        let (start, first) = loop {
            let Some((i, g)) = clusters.next() else {
                break 'walk;
            };
            read += 1;
            if !blank(g) {
                break (i, g);
            }
        };
        // Its end, if it fits in a line; `None` once it is known not to.
        let mut ahead = clusters.clone();
        let mut word_w = grapheme_cells(first);
        let mut end = None;
        while word_w <= w {
            match ahead.next() {
                None => {
                    end = Some(title.len());
                    break;
                }
                Some((i, g)) => {
                    read += 1;
                    if blank(g) {
                        end = Some(i);
                        break;
                    }
                    word_w += grapheme_cells(g);
                }
            }
        }
        if let Some(end) = end {
            let word = &title[start..end];
            clusters = ahead;
            if !line.is_empty() && used + 1 + word_w <= w {
                line.push(' ');
                line.push_str(word);
                used += 1 + word_w;
                continue;
            }
            if !line.is_empty() {
                if lines.len() + 1 == max {
                    more = true;
                    break;
                }
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(word);
            used = word_w;
            continue;
        }
        // A word wider than the line is broken on grapheme boundaries, and
        // what is left of it goes on filling the next line, words and all.
        if !line.is_empty() {
            if lines.len() + 1 == max {
                more = true;
                break;
            }
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        let mut g = first;
        loop {
            let gw = grapheme_cells(g);
            if used > 0 && used + gw > w {
                if lines.len() + 1 == max {
                    more = true;
                    break 'walk;
                }
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push_str(g);
            used += gw;
            match clusters.next() {
                None => break 'walk,
                Some((_, next)) => {
                    read += 1;
                    if blank(next) {
                        break;
                    }
                    g = next;
                }
            }
        }
    }
    if more {
        // The last line carries the ellipsis, after a space when it fits.
        let mark = if unicode { "…" } else { "..." };
        line = cut(&format!("{line} {mark}"), w, unicode);
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    (lines, read)
}

/// The row's lines and the ground each takes.
///
/// `selected` gives the row its room; `marked` draws the cursor and the band
/// on it. They differ on a panel that has lost focus: it keeps its selection
/// open, so Tab does not reflow it, but draws no cursor, because the keys act
/// on the focused panel and two cursors would not say which.
pub(crate) fn lines(
    f: &Facts,
    selected: bool,
    marked: bool,
    fit: &Fit,
    look: &Look,
    unicode: bool,
) -> Vec<(Line<'static>, Ground)> {
    let (title_w, edge_on) = fit.title_w();
    let id_w = fit.cols.id_w;
    let marker = match (marked, unicode) {
        (false, _) => "  ",
        (true, true) => "▸ ",
        (true, false) => "> ",
    };
    let edge_text = f.edge.text(unicode);
    let edge_style = match f.edge {
        Edge::Running(_) => look.running,
        Edge::Blocked => look.warn,
        Edge::Overdue => look.overdue,
        Edge::Due(_) | Edge::Nothing => look.muted,
    };
    let titles = if selected {
        title_lines(&f.title, title_w, fit.title_lines, unicode)
    } else {
        vec![cut(&f.title, title_w, unicode)]
    };
    let mut out = Vec::with_capacity(titles.len() + 1);
    let ground = if marked {
        Ground::Selected
    } else {
        Ground::Plain
    };
    for (i, text) in titles.iter().enumerate() {
        let mut spans = if i == 0 {
            // The priority letter in its colour, in the gap before the title
            // (task #153): in cells the row already had, so no title loses a
            // cell to it. The ID stays quiet, so the letter beside it reads.
            let letter = f.priority_letter();
            vec![
                Span::styled(marker, look.accent),
                Span::styled(
                    render::pad(&format!("#{}", f.short_id), id_w + 1),
                    if marked { look.accent } else { look.muted },
                ),
                Span::styled(letter.unwrap_or(" ").to_string(), look.priority(letter)),
                Span::raw(" ".repeat(ID_GAP - 2)),
            ]
        } else {
            vec![Span::raw(" ".repeat(CURSOR + id_w + ID_GAP))]
        };
        spans.push(Span::styled(
            fill(text, title_w, unicode),
            if marked { look.chosen } else { look.plain },
        ));
        if i == 0 && fit.cols.project_w > 0 {
            let name = f.project.as_deref().unwrap_or("");
            spans.push(Span::raw(" ".repeat(EDGE_GAP)));
            spans.push(Span::styled(
                fill(name, fit.cols.project_w, unicode),
                look.project,
            ));
        }
        if i == 0 && edge_on && !edge_text.is_empty() {
            let pad = fit.cols.edge_w.saturating_sub(cells(&edge_text));
            spans.push(Span::raw(" ".repeat(EDGE_GAP + pad)));
            spans.push(Span::styled(edge_text.clone(), edge_style));
        }
        out.push((Line::from(spans), ground));
    }
    if selected && fit.context {
        let indent = CURSOR + id_w + ID_GAP;
        let room = fit.width.saturating_sub(indent);
        // Its signals in their own colours, read on the band when the row
        // is marked and on the canvas when it is not (task #153).
        let on = if marked { &look.band } else { &look.canvas };
        let mut spans = vec![Span::raw(" ".repeat(indent))];
        let sep = Span::styled(separator(unicode), on.plain);
        for (n, (text, kind)) in context_units(f, room, fit.project, unicode)
            .into_iter()
            .enumerate()
        {
            if n > 0 {
                spans.push(sep.clone());
            }
            let style = match kind {
                Kind::Urgency => on.urgency(f.urgency),
                Kind::Tags => on.tag,
                Kind::Plain => on.plain,
            };
            spans.push(Span::styled(text, style));
        }
        out.push((
            Line::from(spans),
            if marked {
                Ground::Context
            } else {
                Ground::Plain
            },
        ));
    }
    out
}

/// One unit of the context line: its full words, a shorter form, how late
/// it is dropped (higher goes first), and which colour it takes.
struct Unit {
    full: String,
    short: Option<String>,
    drop: u8,
    kind: Kind,
}

/// The colour a context unit is drawn in (task #153).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Plain,
    Urgency,
    Tags,
}

fn separator(unicode: bool) -> &'static str {
    if unicode {
        "  ·  "
    } else {
        "  -  "
    }
}

impl Facts {
    /// `H`, `M` or `L`, or nothing for a task without a priority (or with
    /// one this row does not know how to colour).
    fn priority_letter(&self) -> Option<&str> {
        self.priority
            .as_deref()
            .filter(|p| matches!(*p, "H" | "M" | "L"))
    }
}

/// The selected task's context line, fitted to `room` cells by shortening
/// units, then dropping whole units, and only then cutting.
///
/// A running task says how long this run has gone and since when, then its
/// deadline and estimate: the three numbers a work block is checked against.
/// Any other says its urgency, estimate and tags — the columns the unselected
/// rows leave out — and its date when the edge says something else. Its
/// priority is the letter beside the ID, so it is not said again (task #153).
#[cfg(test)]
pub(crate) fn context(f: &Facts, room: usize, project: bool, unicode: bool) -> String {
    context_units(f, room, project, unicode)
        .into_iter()
        .map(|(text, _)| text)
        .collect::<Vec<_>>()
        .join(separator(unicode))
}

/// [`context`]'s units as drawn, each with the colour it takes. When even
/// one unit does not fit, the line is one plain unit, cut.
fn context_units(f: &Facts, room: usize, project: bool, unicode: bool) -> Vec<(String, Kind)> {
    let mut units: Vec<Unit> = Vec::new();
    let unit = |full: String, short: Option<String>, drop: u8| Unit {
        full,
        short,
        drop,
        kind: Kind::Plain,
    };
    let of = |kind: Kind, u: Unit| Unit { kind, ..u };
    let due_unit = |drop: u8| {
        f.due.as_ref().map(|d| {
            // `due today 17:00` shortens to `due 17:00` on the day itself.
            let short = d.strip_prefix("today ").map(|c| format!("due {c}"));
            unit(format!("due {d}"), short, drop)
        })
    };
    if let Edge::Running(secs) = f.edge {
        units.push(unit(format!("Running {}", dur_compact(secs)), None, 0));
        if let Some(s) = &f.since {
            units.push(unit(format!("since {s} UTC"), None, 4));
        }
        units.extend(due_unit(2));
        if let Some(e) = &f.estimate {
            units.push(unit(e.clone(), None, 3));
        }
        if f.blocked {
            units.push(unit("blocked".to_string(), None, 1));
        }
    } else {
        units.push(of(
            Kind::Urgency,
            unit(format!("{:.1}", f.urgency), None, 1),
        ));
        if let Some(e) = &f.estimate {
            units.push(unit(format!("{e} estimate"), Some(e.clone()), 3));
        }
        if !f.tags.is_empty() {
            let tags = f
                .tags
                .iter()
                .map(|t| format!("+{t}"))
                .collect::<Vec<_>>()
                .join(" ");
            units.push(of(Kind::Tags, unit(tags, None, 4)));
        }
        // The date is on the edge unless something more urgent took it.
        if !matches!(f.edge, Edge::Due(_)) {
            units.extend(due_unit(2));
        }
    }
    if let Some(p) = f.project.as_ref().filter(|_| project) {
        units.push(unit(p.clone(), None, 3));
    }
    let sep = separator(unicode);
    let pick = |u: &Unit, short: bool| match (&u.short, short) {
        (Some(s), true) => s.clone(),
        _ => u.full.clone(),
    };
    let join = |us: &[Unit], short: bool| {
        us.iter()
            .map(|u| match (&u.short, short) {
                (Some(s), true) => s.as_str(),
                _ => u.full.as_str(),
            })
            .collect::<Vec<_>>()
            .join(sep)
    };
    let mut short = false;
    let mut line = join(&units, false);
    if cells(&line) > room {
        short = true;
        line = join(&units, true);
    }
    while cells(&line) > room && units.len() > 1 {
        let worst = units
            .iter()
            .enumerate()
            .max_by_key(|(i, u)| (u.drop, *i))
            .map(|(i, _)| i)
            .unwrap_or(0);
        units.remove(worst);
        line = join(&units, true);
    }
    if cells(&line) > room {
        let kind = match units.as_slice() {
            [only] => only.kind,
            _ => Kind::Plain,
        };
        return vec![(cut(&line, room, unicode), kind)];
    }
    units.iter().map(|u| (pick(u, short), u.kind)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn ferry() -> Value {
        json!({
            "short_id": 42,
            "title": "Keep the last ferry timetable available offline when the harbor connection drops",
            "status": "pending",
            "priority": "H",
            "urgency": 13.5,
            "estimate": "PT2H",
            "tags": ["mobile", "offline"],
            "due": "2026-09-16T17:00:00Z",
        })
    }

    fn text(lines: &[(Line<'static>, Ground)]) -> Vec<String> {
        lines
            .iter()
            .map(|(l, _)| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    fn fit(width: usize, cols: Columns) -> Fit {
        Fit {
            width,
            cols,
            title_lines: 4,
            context: true,
            project: false,
        }
    }

    fn look() -> Look {
        Look::of(
            &crate::theme::builtin(crate::theme::DEFAULT_THEME).unwrap(),
            &Caps::PLAIN,
        )
    }

    /// #71: the clock is this run's, from `active_since`, not the stored
    /// tracked total — a first run started at 11:48 reads 12 minutes at
    /// 12:00 with nothing tracked before it, and a task with hours tracked
    /// from earlier runs still reads 12 minutes.
    #[test]
    fn the_running_clock_counts_this_run_from_active_since() {
        let now = at("2026-09-16T12:00:00Z");
        for tracked in ["PT0S", "PT12M", "PT5H"] {
            let mut v = ferry();
            v["status"] = json!("active");
            v["active_since"] = json!("2026-09-16T11:48:00Z");
            v["tracked"] = json!(tracked);
            let f = Facts::from_json(&v, now);
            assert_eq!(f.edge(), &Edge::Running(12 * 60), "tracked {tracked}");
            assert_eq!(f.edge().text(false), "* 12m");
            assert_eq!(f.edge().text(true), "▶ 12m");
            assert_eq!(
                context(&f, 200, false, true),
                "Running 12m  ·  since 11:48 UTC  ·  due today 17:00  ·  2h"
            );
        }
    }

    /// A clock that ran backwards (a pinned or skewed `now` before the
    /// start) reads zero rather than a negative span.
    #[test]
    fn a_start_after_now_reads_zero() {
        let mut v = ferry();
        v["active_since"] = json!("2026-09-16T12:05:00Z");
        let f = Facts::from_json(&v, at("2026-09-16T12:00:00Z"));
        assert_eq!(f.edge(), &Edge::Running(0));
    }

    /// #65: an unselected row is one line, the title cut to its column and
    /// the edge whole at the right; the selected row wraps the whole title
    /// and puts urgency, estimate and tags under it. The priority stays the
    /// letter beside the ID and is not said twice (task #153).
    #[test]
    fn only_the_selected_row_wraps_and_its_context_follows() {
        let now = at("2026-09-16T12:00:00Z");
        let f = Facts::from_json(&ferry(), now);
        let cols = Columns::of([&f]);
        assert_eq!(
            cols,
            Columns {
                id_w: 3,
                edge_w: 11,
                project_w: 0
            }
        );
        let fit = fit(76, cols);
        let plain = text(&lines(&f, false, false, &fit, &look(), true));
        assert_eq!(plain.len(), 1);
        assert_eq!(cells(&plain[0]), 76);
        assert!(plain[0].ends_with("  today 17:00"), "{plain:?}");
        assert!(
            plain[0].starts_with("  #42 H Keep the last ferry"),
            "{plain:?}"
        );
        assert!(plain[0].contains('…'), "{plain:?}");

        let sel = text(&lines(&f, true, true, &fit, &look(), false));
        assert_eq!(
            sel,
            [
                "> #42 H Keep the last ferry timetable available offline when     today 17:00",
                "        the harbor connection drops                            ",
                "        13.5  -  2h estimate  -  +mobile +offline",
            ]
        );
        assert_eq!(height(&f, true, &fit), 3);
        assert_eq!(height(&f, false, &fit), 1);
    }

    /// The edge is a whole deadline, timer or state at every reference size,
    /// and IDs and titles start in the same column on every row.
    #[test]
    fn the_edge_is_never_clipped_and_titles_align() {
        let now = at("2026-09-16T12:00:00Z");
        let mut late = ferry();
        late["short_id"] = json!(7);
        late["due"] = json!("2026-09-15T12:00:00Z");
        let mut stuck = ferry();
        stuck["short_id"] = json!(105);
        stuck["blocked"] = json!(true);
        let rows: Vec<Facts> = [ferry(), late, stuck]
            .iter()
            .map(|v| Facts::from_json(v, now))
            .collect();
        let cols = Columns::of(&rows);
        for width in [52, 76, 116] {
            let fit = fit(width, cols);
            let drawn: Vec<String> = rows
                .iter()
                .map(|f| text(&lines(f, false, false, &fit, &look(), true)).remove(0))
                .collect();
            assert!(drawn[0].ends_with("today 17:00"), "{drawn:?}");
            assert!(drawn[1].ends_with("  ! overdue"), "{drawn:?}");
            assert!(drawn[2].ends_with("    blocked"), "{drawn:?}");
            for d in &drawn {
                assert_eq!(cells(d), width, "{d:?}");
                assert_eq!(d.find("Keep"), drawn[0].find("Keep"), "{drawn:?}");
            }
        }
    }

    /// A title in wide characters with combining marks, and no spaces to
    /// wrap on, stays inside its cells on every line and loses no grapheme.
    #[test]
    fn wide_and_combining_titles_stay_within_their_cells() {
        let now = at("2026-09-16T12:00:00Z");
        let title =
            "東京港の最終フェリー時刻表をオフラインでも読めるようにする — cafe\u{301} nai\u{308}ve";
        let mut v = ferry();
        v["title"] = json!(title);
        let f = Facts::from_json(&v, now);
        let cols = Columns::of([&f]);
        for width in [52, 76] {
            let fit = fit(width, cols);
            let sel = text(&lines(&f, true, true, &fit, &look(), true));
            for line in &sel {
                assert!(cells(line) <= width, "{width}: {line:?}");
            }
            let (title_w, _) = fit.title_w();
            let joined: String = title_lines(title, title_w, 9, true).concat();
            assert_eq!(
                joined.replace(' ', ""),
                title.replace(' ', ""),
                "a grapheme was lost or split at {width}"
            );
            let plain = text(&lines(&f, false, false, &fit, &look(), true));
            assert_eq!(cells(&plain[0]), width);
        }
    }

    /// The row's lines drawn into a buffer wider than the row, as the screens
    /// draw them, so a line that overflows shows up past `width`.
    fn painted(drawn: &[(Line<'static>, Ground)], width: usize) -> ratatui::buffer::Buffer {
        let area = ratatui::layout::Rect::new(0, 0, width as u16 + 12, drawn.len() as u16);
        let mut buf = ratatui::buffer::Buffer::empty(area);
        for (y, (line, _)) in drawn.iter().enumerate() {
            buf.set_line(0, y as u16, line, area.width);
        }
        buf
    }

    fn cells_of(buf: &ratatui::buffer::Buffer, y: u16, from: u16, to: u16) -> String {
        (from..to).map(|x| buf[(x, y)].symbol()).collect()
    }

    /// Review round 1 (blocker): the row measured whole strings, where
    /// `unicode-width` reads lam–alef as one ligature cell, but the buffer
    /// draws grapheme by grapheme, two cells. A title of them was padded as
    /// if it were half its width, so it ran over the edge and lost half its
    /// text. Every row is measured, wrapped, cut and padded the way the
    /// buffer draws it, and the edge sits whole in the row's last cells.
    #[test]
    fn a_mixed_width_lam_alef_title_keeps_its_edge_whole_in_the_buffer() {
        let now = at("2026-09-16T12:00:00Z");
        let title = format!("{} 東京港 ferry {} café", "لا".repeat(30), "لا لا ".repeat(8));
        let mut v = ferry();
        v["title"] = json!(title);
        let f = Facts::from_json(&v, now);
        let cols = Columns::of([&f]);
        for width in [40usize, 60, 76, 116] {
            let fit = fit(width, cols);
            for selected in [false, true] {
                let drawn = lines(&f, selected, selected, &fit, &look(), true);
                let buf = painted(&drawn, width);
                let w = width as u16;
                let edge = cells_of(&buf, 0, w - 11, w);
                assert_eq!(edge, "today 17:00", "{width} selected={selected}");
                for y in 0..drawn.len() as u16 {
                    let past = cells_of(&buf, y, w, w + 12);
                    assert_eq!(past.trim(), "", "{width}: line {y} ran past its row");
                }
            }
            let (title_w, _) = fit.title_w();
            let joined: String = title_lines(&title, title_w, 99, true).concat();
            assert_eq!(
                joined.replace(' ', ""),
                title.replace(' ', ""),
                "a grapheme was lost at {width}"
            );
            for l in title_lines(&title, title_w, 99, true) {
                assert!(cells(&l) <= title_w, "{width}: {l:?}");
            }
        }
    }

    /// Review round 2: words were split with `split_whitespace` before the
    /// graphemes were read, so a space carrying a combining mark (U+0020
    /// U+0301, one cluster) was cut in two. The mark started the next line
    /// alone, a zero-width cluster the buffer drops, and the accent vanished
    /// from the continuation. A break is now a cluster that is only white
    /// space, so the space and its mark stay one unit.
    #[test]
    fn a_space_carrying_a_combining_mark_is_not_a_word_break() {
        let now = at("2026-09-16T12:00:00Z");
        let title = "Ferry abcdefghijklmnopq \u{301}x";
        let mut v = ferry();
        v["title"] = json!(title);
        let f = Facts::from_json(&v, now);
        let cols = Columns::of([&f]);
        for width in 30usize..=60 {
            let fit = fit(width, cols);
            let drawn = lines(&f, true, true, &fit, &look(), true);
            let buf = painted(&drawn, width);
            let symbols: String = (0..drawn.len() as u16)
                .map(|y| cells_of(&buf, y, 0, width as u16))
                .collect();
            assert!(
                symbols.contains(" \u{301}") && symbols.contains('x'),
                "{width}: the accent was lost: {:?}",
                text(&drawn)
            );
        }
    }

    /// Review round 1: a title with no spaces was measured whole once per
    /// line it made, and every line was built before the budget cut them.
    /// The walk reads each grapheme cluster once and stops at the last line
    /// it may show: for 200,000 CJK characters at 40 cells and four lines it
    /// reads the 80 it shows, a line's worth of lookahead and the one that
    /// overflowed, not the 200,000. Counted rather than timed: a clock bound
    /// failed on a loaded debug runner (187 ms), and a count cannot.
    #[test]
    fn a_long_unbroken_title_is_walked_once_and_only_as_far_as_it_shows() {
        let title = "港".repeat(200_000);
        let (got, read) = wrap(&title, 40, 4, true);
        assert_eq!(got.len(), 4);
        assert!(got[3].ends_with('…'), "{got:?}");
        assert!(got.iter().all(|l| cells(l) <= 40), "{got:?}");
        let shown: usize = got.iter().map(|l| l.graphemes(true).count()).sum();
        assert!(
            read <= shown + 40 + 1,
            "read {read} clusters to show {shown}"
        );
        // Words and spaces alike: a long title of short words stops too.
        let words = "ferry ".repeat(50_000);
        let (got, read) = wrap(&words, 40, 4, true);
        assert_eq!(got.len(), 4);
        let shown: usize = got.iter().map(|l| l.graphemes(true).count()).sum();
        assert!(
            read <= shown + 40 + 1,
            "read {read} clusters to show {shown}"
        );
    }

    /// The wall-clock figure behind the count above, kept out of the suite:
    /// `cargo test -p tasqx-cli --release -- --ignored wrap_timing --nocapture`.
    #[test]
    #[ignore = "benchmark, not a check: run it by hand"]
    fn wrap_timing() {
        let title = "港".repeat(200_000);
        let started = std::time::Instant::now();
        for _ in 0..100 {
            std::hint::black_box(wrap(std::hint::black_box(&title), 40, 4, true));
        }
        eprintln!("wrap: {:?} per call", started.elapsed() / 100);
    }

    /// A redraw measures the clock again from `active_since`, and a clock
    /// that has grown past the edge column it was measured into (`59m` to
    /// `1h01`) widens the column rather than pushing the row past its width.
    #[test]
    fn a_retimed_clock_moves_and_widens_its_column() {
        let mut v = ferry();
        v.as_object_mut().unwrap().remove("due");
        v["active_since"] = json!("2026-09-16T11:00:00Z");
        let mut f = Facts::from_json(&v, at("2026-09-16T11:59:00Z"));
        let mut cols = Columns::of([&f]);
        assert_eq!(cols.edge_w, cells("▶ 59m"));
        f.retime(at("2026-09-16T12:01:00Z"));
        assert_eq!(f.edge(), &Edge::Running(61 * 60));
        cols.widen(&f);
        let row = text(&lines(&f, false, false, &fit(60, cols), &look(), true)).remove(0);
        assert!(row.ends_with("  ▶ 1h01"), "{row:?}");
        assert_eq!(cells(&row), 60, "{row:?}");
    }

    /// The rest of a word broken at the edge keeps filling its line: the
    /// words after it join it rather than starting a line of their own.
    #[test]
    fn the_rest_of_a_broken_word_is_filled_like_any_line() {
        let lines = title_lines("東京港の最終フェリー時刻表 — café naïve", 12, 9, true);
        assert_eq!(
            lines,
            ["東京港の最終", "フェリー時刻", "表 — café", "naïve"]
        );
        for l in &lines {
            assert!(cells(l) <= 12, "{l:?}");
        }
    }

    /// A title longer than the lines it is given ends in an ellipsis, so a
    /// cut is never mistaken for the end.
    #[test]
    fn a_title_past_its_line_budget_ends_in_an_ellipsis() {
        let lines = title_lines("one two three four five six seven", 9, 2, true);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with('…'), "{lines:?}");
        assert!(cells(&lines[1]) <= 9);
    }

    /// The context line drops whole units before cutting, the tags first,
    /// and shortens `2h estimate` to `2h` before dropping anything.
    #[test]
    fn the_context_line_shortens_then_drops_whole_units() {
        let f = Facts::from_json(&ferry(), at("2026-09-16T12:00:00Z"));
        assert_eq!(
            context(&f, 60, false, true),
            "13.5  ·  2h estimate  ·  +mobile +offline"
        );
        assert_eq!(
            context(&f, 40, false, true),
            "13.5  ·  2h  ·  +mobile +offline"
        );
        assert_eq!(context(&f, 20, false, true), "13.5  ·  2h");
        let mut v = ferry();
        v["active_since"] = json!("2026-09-16T11:48:00Z");
        let f = Facts::from_json(&v, at("2026-09-16T12:00:00Z"));
        assert_eq!(
            context(&f, 40, false, true),
            "Running 12m  ·  due 17:00  ·  2h"
        );
    }

    /// The project joins the context only where the list asks for it, and is
    /// dropped before the urgency figure when the line runs short.
    #[test]
    fn the_project_is_named_only_where_the_list_asks() {
        let mut v = ferry();
        v["project"] = json!("harbor");
        let f = Facts::from_json(&v, at("2026-09-16T12:00:00Z"));
        assert!(!context(&f, 200, false, true).contains("harbor"));
        assert_eq!(
            context(&f, 200, true, true),
            "13.5  ·  2h estimate  ·  +mobile +offline  ·  harbor"
        );
        assert_eq!(context(&f, 20, true, true), "13.5  ·  2h");
    }
}
