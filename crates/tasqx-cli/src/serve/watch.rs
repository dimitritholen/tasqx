//! `tasqx watch` on a terminal: what a frame says, the bytes that draw it, and
//! the loop that decides when to draw one (D321).
//!
//! Not a ratatui screen, and not a second renderer beside one (D102): there is
//! no `Terminal`, no widget tree and no cell diff here. The rows come from the
//! renderers the other screens use, as styled lines, and [`paint`] writes those
//! lines over the ones already there. The screen is never cleared before it is
//! redrawn, so there is no blank frame to see.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use jiff::Timestamp;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;

use crate::render;
use crate::theme::Ctx;
use crate::tui::task_row::{self, Columns, Facts, Fit, Look};
use crate::tui::{self, Hint, Key, Surface};

pub(super) mod terminal;

/// How often the loop looks at the window's size. `watch` reads no keys, so no
/// resize event reaches it; a tenth of a second follows a dragged edge, and a
/// look that finds nothing new writes nothing.
const TICK: Duration = Duration::from_millis(100);

/// How long a frame may stand before it is written again unchanged, in
/// seconds. A window that shrinks and comes back between two looks has lost
/// cells, and on Windows, where no signal says so, this is what puts them back.
const STANDS: i64 = if cfg!(windows) { 5 } else { 60 };

/// A window this wide shows each task's project, whatever its title loses.
const WIDE: usize = 120;

/// Below this width a line uses the last cell too: there is no room to spare.
const NARROW: usize = 5;

/// What [`follow`] answers when the connection's thread is gone without a word:
/// it panicked, and the panic is already on the normal screen.
const FEED_GONE: &str = "the thread that reads the queue stopped";

/// What the connection's thread tells the loop.
pub(super) enum Update {
    /// The queue as the daemon answered it, and how many changes were dropped
    /// before the push that asked for it (#249).
    Queue { result: Value, dropped: i64 },
    /// The daemon went away; the thread is trying to reach it again.
    Lost,
    /// The daemon refused the question. There is nothing more to draw.
    Refused(String),
}

/// What the screen shows: the last answer, and how it was come by.
pub(super) struct View {
    /// What was asked for: the filter, as the daemon was sent it.
    pub filter: String,
    pub result: Value,
    /// Changes the daemon dropped because this view was not keeping up.
    pub dropped: i64,
    /// Whether a frame has said so. Until one has, the count is carried over
    /// to the next answer.
    pub told: bool,
    /// When `result` was read. `None` before the first answer.
    pub read: Option<Timestamp>,
    pub lost: bool,
}

/// One line of a frame and the ground it lies on.
type Row = (Line<'static>, Style);

/// `watch` answers one key. It reads none: the terminal turns this one into
/// the interrupt that [`super::watch_screen`] handles.
const KEYS: &[Key] = &[Key {
    keys: "ctrl-c",
    help: "stop watching",
    footer: Some(Hint {
        keys: "ctrl-c",
        word: "stop",
        rank: 0,
    }),
}];

/// The frame's lines, top first: `h` of them for a window of `h`.
///
/// `pick`'s screen without its cursor (D312): a header, `TASKS … by urgency`,
/// one line per task, the range, the key strip. A pane too short for all of
/// that gives up the label, then the range's own line, then the header, then
/// the strip, and always keeps a task. It draws at any size, where the screens
/// that take keys stop at a floor (D285): there is no key here to press on a
/// row that cannot be seen.
///
/// Also answers whether the frame says how many changes were dropped: the
/// notice shares its line with the range, and a narrow window has no room
/// for it.
fn rows(ctx: &Ctx, view: &View, now: Timestamp, w: usize, h: usize) -> (Vec<Row>, bool) {
    let mut told = false;
    let surface = Surface::of(&ctx.theme, &ctx.caps);
    let sty = |role: &str| tui::rt_style(ctx.theme.role(role), &ctx.caps);
    let unicode = ctx.caps.unicode;
    let empty = Vec::new();
    let tasks = view.result["tasks"].as_array().unwrap_or(&empty);
    let count = tasks.len();
    // The engine cuts a long answer into pages (D110); `total` is all of it.
    let total = view.result["total"].as_u64().unwrap_or(0) as usize;
    let total = total.max(count);

    let (header, label, range_line, strip) = (h >= 3, h >= 8, h >= 5, h >= 2);
    let top = usize::from(header) + 2 * usize::from(label);
    let room = h - top - usize::from(range_line) - usize::from(strip);
    let shown = count.min(room);
    let hidden = shown < total;

    let mut out: Vec<Row> = Vec::with_capacity(h);
    if header {
        out.push((header_line(ctx, view, tasks, total, now, w), surface.canvas));
    }
    if label {
        let (name, order) = ("TASKS", "by urgency");
        let gap = w.saturating_sub(2 + name.len() + order.len());
        out.push((Line::default(), surface.canvas));
        out.push((
            Line::from(vec![
                Span::raw(" "),
                Span::styled(name, sty("table.label")),
                Span::raw(" ".repeat(gap)),
                Span::styled(order, sty("table.label")),
            ]),
            surface.canvas,
        ));
    }

    // Columns over the whole answer, so a title does not move sideways when
    // the window grows a row.
    let facts: Vec<Facts> = tasks.iter().map(|t| Facts::from_json(t, now)).collect();
    let fit = Fit {
        width: w.saturating_sub(2),
        cols: Columns::of(&facts),
        title_lines: 1,
        context: false,
        project: false,
    }
    .with_projects(&facts, w >= WIDE);
    let whole_ids = 3 + fit.cols.id_w <= line_cells(w);
    let look = Look::of(&ctx.theme, &ctx.caps);
    for f in &facts[..shown] {
        if !whole_ids {
            // Too narrow for the row's margins and its ID: the ID, or as much
            // of its number as there is room for.
            let id = format!("#{}", f.short_id);
            let id = if id.len() > w { &id[1..] } else { &id };
            let id = Span::styled(id.to_string(), sty("muted"));
            out.push((Line::from(id), surface.canvas));
            continue;
        }
        for (mut line, _) in task_row::lines(f, false, false, &fit, &look, unicode) {
            line.spans.insert(0, Span::raw(" "));
            out.push((line, surface.canvas));
        }
    }
    if count == 0 && room > 0 && view.read.is_some() {
        let msg = format!("No tasks match {}.", render::san(&view.filter));
        let msg = render::truncate(&msg, w.saturating_sub(4), unicode);
        out.push((
            Line::from(vec![Span::raw("   "), Span::styled(msg, sty("muted"))]),
            surface.canvas,
        ));
    }
    out.resize(top + room, (Line::default(), surface.canvas));

    if range_line {
        let mut spans = vec![Span::raw(" ")];
        let mut left = w.saturating_sub(2);
        if hidden {
            let dash = if unicode { "–" } else { "-" };
            let range = format!("1{dash}{shown} of {total}");
            left = left.saturating_sub(render::width(&range) + 3);
            spans.push(Span::styled(range, sty("muted")));
            spans.push(Span::raw("   "));
        }
        let note = match view.read.filter(|_| view.lost) {
            Some(read) => {
                let t = read.to_zoned(jiff::tz::TimeZone::UTC).time();
                Some(format!(
                    "connection lost; tasks as of {:02}:{:02} UTC",
                    t.hour(),
                    t.minute()
                ))
            }
            None if view.lost => Some("connection lost; no tasks read yet".to_string()),
            None => (view.dropped > 0).then(|| {
                format!(
                    "{} event(s) dropped while this view was not keeping up; \
                     the repaint is current",
                    view.dropped
                )
            }),
        };
        if let Some(n) = note {
            let said = render::truncate(&n, left, unicode);
            told = !view.lost && said.starts_with(&format!("{} event(s) dropped", view.dropped));
            spans.push(Span::styled(said, sty("warn")));
        }
        out.push((Line::from(spans), surface.canvas));
    }
    if strip {
        // With no line of its own the range sits at the strip's right end.
        let position = (!range_line && hidden).then_some((0, shown, total));
        let spans = tui::key_bar(
            KEYS,
            w.saturating_sub(1) as u16,
            position,
            surface.key,
            surface.keys,
            unicode,
        );
        out.push((Line::from(spans), surface.keys));
    }
    (out, told)
}

/// The header: the screen's name, the question, what the answer holds in
/// `list`'s own summary, and at the right whether it is still coming in. The
/// facts are counted over every task the daemon sent, so a late one below the
/// fold is still said.
fn header_line(
    ctx: &Ctx,
    view: &View,
    tasks: &[Value],
    total: usize,
    now: Timestamp,
    w: usize,
) -> Line<'static> {
    let sty = |role: &str| tui::rt_style(ctx.theme.role(role), &ctx.caps);
    let unicode = ctx.caps.unicode;
    let (state, role) = match (view.lost, unicode) {
        (false, _) => ("live", "accent"),
        (true, true) => ("reconnecting…", "warn"),
        (true, false) => ("reconnecting...", "warn"),
    };
    let name = "watch";
    let state_w = render::width(state);
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(name, sty("header")),
        Span::raw("   "),
    ];
    let lead = 1 + name.len() + 3;
    let refs: Vec<&Value> = tasks.iter().collect();
    let table: Vec<render::TaskRow> = tasks
        .iter()
        .map(|t| render::task_row(t, now, unicode))
        .collect();
    let summary = render::table_summary(
        &Ctx {
            theme: ctx.theme.clone(),
            caps: ctx.caps,
            cols: w.saturating_sub(lead + 3 + state_w + 1),
            time_format: ctx.time_format,
        },
        &render::Summary {
            tasks: &refs,
            rows: &table,
            count: tasks.len() as i64,
            total: total as i64,
            label: Some(&render::san(&view.filter)),
            now,
            day_grouped: false,
        },
    );
    // Before the first answer there is nothing to count.
    let summary = match view.read {
        Some(_) => summary,
        None => render::truncate(
            &render::san(&view.filter),
            w.saturating_sub(lead + 3 + state_w + 1),
            unicode,
        ),
    };
    // Measured after the fact as well: a count is never dropped (rule 2), so
    // in a narrow pane the summary can want more than its share.
    let mut used = lead;
    for s in tui::painted_line(&summary).spans {
        used += render::width(&s.content);
        spans.push(s);
    }
    if used + 1 + state_w < w {
        spans.push(Span::raw(" ".repeat(w - 1 - state_w - used)));
        spans.push(Span::styled(state, sty(role)));
    }
    Line::from(spans)
}

/// The bytes that draw `rows` over a `w`-cell window: home, each line written
/// over the old one and the rest of it cleared, then everything below cleared.
///
/// Between `?2026h` and `?2026l` a terminal that knows synchronized output
/// shows the whole frame at once. One that does not ignores both and draws as
/// it reads: it never sees a cleared screen, but where a frame puts a narrow
/// glyph over half of a wide one, the other half is blank until the next glyph.
/// Automatic wrap is off for the frame, so a window narrowed after its size
/// was read cuts a line instead of folding it. Each line is placed by its row
/// number, so one made shorter does not scroll; the lines past its end land on
/// its last one, until the next look draws the frame that fits.
fn paint(rows: &[Row], w: usize) -> String {
    let mut out = String::from("\x1b[?2026h\x1b[?7l\x1b[H");
    let room = line_cells(w);
    for (y, (line, ground)) in rows.iter().enumerate() {
        if y > 0 {
            out.push_str(&format!("\x1b[{};1H", y + 1));
        }
        let mut used = 0;
        for span in &line.spans {
            let (text, cells) = task_row::head(&span.content, room - used);
            out.push_str(&sgr(ground.patch(span.style)));
            out.push_str(text);
            used += cells;
        }
        out.push_str(&sgr(*ground));
        out.push_str(&" ".repeat(room - used));
        if room < w {
            out.push_str("\x1b[K");
        }
    }
    if room < w {
        out.push_str("\x1b[J");
    }
    out.push_str("\x1b[0m\x1b[?7h\x1b[?2026l");
    out
}

/// The cells a line of a `w`-cell window may use. The last one is left to the
/// clear: a glyph written there leaves the cursor on it, and the clear would
/// take it away again. A window too narrow to spare it goes without clears.
fn line_cells(w: usize) -> usize {
    if w < NARROW {
        w
    } else {
        w - 1
    }
}

/// `style` as one SGR sequence that starts from nothing. The 16 basic colours
/// go out as the basic codes, which a terminal that knows no `38;5` reads
/// (`tui::BasicSgr` does the same for the ratatui screens).
fn sgr(style: Style) -> String {
    let mut out = String::from("\x1b[0");
    for (m, code) in [
        (Modifier::BOLD, 1),
        (Modifier::DIM, 2),
        (Modifier::UNDERLINED, 4),
    ] {
        if style.add_modifier.contains(m) {
            out.push_str(&format!(";{code}"));
        }
    }
    for (colour, base) in [(style.fg, 30), (style.bg, 40)] {
        match colour {
            Some(Color::Rgb(r, g, b)) => out.push_str(&format!(";{};2;{r};{g};{b}", base + 8)),
            Some(Color::Indexed(n @ 0..=7)) => out.push_str(&format!(";{}", base + n)),
            Some(Color::Indexed(n @ 8..=15)) => out.push_str(&format!(";{}", base + 52 + n)),
            Some(Color::Indexed(n)) => out.push_str(&format!(";{};5;{n}", base + 8)),
            _ => {}
        }
    }
    out.push('m');
    out
}

/// One whole frame for a `w` x `h` window, and whether it says how many
/// changes were dropped.
fn frame(ctx: &Ctx, view: &View, now: Timestamp, (w, h): (u16, u16)) -> (String, bool) {
    let (rows, told) = rows(ctx, view, now, w.into(), h.into());
    (paint(&rows, w.into()), told)
}

/// The last frame written.
struct Drawn {
    size: (u16, u16),
    /// When it was last made, to the second: the words move no faster.
    second: i64,
    /// When it was last written.
    written: i64,
    bytes: String,
}

/// Draw `view`, then again whenever the queue, the window or the words on
/// screen change, until the reader leaves (`Ok`), the daemon refuses, or the
/// terminal or the connection's thread fails.
///
/// `look` answers the window's size and whether it was told of a change since
/// it was last asked, which counts even when the size reads the same. It and
/// `now` are read before every frame, never once at the start. A frame whose
/// bytes are the ones already on screen is not written, unless the window
/// changed under it or it has stood for [`STANDS`].
///
/// `write` answers whether the reader is still there, as [`terminal::Terminal::draw`]
/// does.
pub(super) fn follow(
    ctx: &Ctx,
    mut view: View,
    updates: &Receiver<Update>,
    mut look: impl FnMut() -> ((u16, u16), bool),
    mut now: impl FnMut() -> Timestamp,
    mut write: impl FnMut(&str) -> std::io::Result<bool>,
) -> Result<(), String> {
    let mut drawn: Option<Drawn> = None;
    let mut fresh = true;
    loop {
        let ((size, moved), t) = (look(), now());
        let second = t.as_second();
        if fresh
            || moved
            || drawn
                .as_ref()
                .is_none_or(|d| d.size != size || d.second != second)
        {
            let (bytes, told) = frame(ctx, &view, t, size);
            let written = drawn
                .as_ref()
                .filter(|d| !moved && d.size == size && d.bytes == bytes)
                .map(|d| d.written)
                .filter(|w| (second - w).abs() < STANDS);
            if written.is_none() {
                match write(&bytes) {
                    Ok(true) => {}
                    Ok(false) => return Ok(()),
                    Err(e) => return Err(format!("cannot write to stdout: {e}")),
                }
            }
            view.told |= told;
            drawn = Some(Drawn {
                size,
                second,
                written: written.unwrap_or(second),
                bytes,
            });
            fresh = false;
        }
        let mut next = match updates.recv_timeout(TICK) {
            Ok(u) => Some(u),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Err(FEED_GONE.to_string()),
        };
        // A burst of pushes is one frame: the last answer holds them all.
        while let Some(u) = next {
            fresh = true;
            match u {
                Update::Queue { result, dropped } => {
                    let untold = if view.told { 0 } else { view.dropped };
                    view = View {
                        filter: view.filter,
                        result,
                        dropped: untold + dropped,
                        told: false,
                        read: Some(now()),
                        lost: false,
                    }
                }
                Update::Lost => view.lost = true,
                Update::Refused(e) => return Err(e),
            }
            next = updates.try_recv().ok();
        }
    }
}

#[cfg(test)]
mod tests;
