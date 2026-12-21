//! `tasqx watch` on a terminal: what a frame says, the bytes that draw it, and
//! the loop that decides when to draw one (D321).
//!
//! Not a ratatui screen, and not a second renderer beside one (D102): there is
//! no `Terminal`, no widget tree and no cell diff here. The rows come from the
//! renderers the other screens use, as styled lines, and [`paint`] writes those
//! lines over the ones already there. Nothing is cleared before it is
//! redrawn, so there is no blank frame to see.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use jiff::Timestamp;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use serde_json::Value;

use crate::render;
use crate::theme::Ctx;
use crate::tui::{self, Surface};

/// How often the loop looks at the window's size. `watch` reads no keys, so no
/// resize event reaches it; a tenth of a second follows a dragged edge, and a
/// look that finds nothing new writes nothing.
const TICK: Duration = Duration::from_millis(100);

/// What the connection's thread tells the loop.
pub(super) enum Update {
    /// The queue as the daemon answered it, and what to say about the push
    /// that asked for it.
    Queue { result: Value, note: Option<String> },
    /// The daemon went away; the thread is trying to reach it again.
    Lost,
    /// The daemon refused the question. There is nothing more to draw.
    Refused(String),
}

/// What the screen shows: the last answer, and how it was come by.
pub(super) struct View {
    pub result: Value,
    pub note: Option<String>,
    /// When `result` was read.
    pub read: Timestamp,
    pub lost: bool,
}

/// One line of a frame and the ground it lies on.
type Row = (Line<'static>, Style);

/// The frame's lines, top first, never more than `h` of them.
fn rows(ctx: &Ctx, view: &View, now: Timestamp, w: usize, h: usize) -> Vec<Row> {
    let canvas = Surface::of(&ctx.theme, &ctx.caps).canvas;
    let note = match view.lost {
        true => {
            let t = view.read.to_zoned(jiff::tz::TimeZone::UTC).time();
            Some(format!(
                "connection lost, reconnecting; tasks as of {:02}:{:02} UTC",
                t.hour(),
                t.minute()
            ))
        }
        false => view.note.clone(),
    };
    // Summary, blank, header (D117), plus the status note when there is one.
    let chrome = 3 + usize::from(note.is_some());
    let result = super::bound_to_viewport(view.result.clone(), h, chrome);
    let ctx = Ctx {
        theme: ctx.theme.clone(),
        caps: ctx.caps,
        cols: ctx.cols,
        time_format: ctx.time_format,
    }
    // The last cell of a line is left blank (`paint`).
    .with_cols(w.saturating_sub(1));
    let mut out: Vec<Row> = Vec::new();
    if let Some(n) = note {
        out.push((tui::painted_line(&ctx.paint("warn", &n)), canvas));
    }
    for line in render::task_table(&ctx, &result, now).lines() {
        out.push((tui::painted_line(line), canvas));
    }
    out.truncate(h);
    out
}

/// The bytes that draw `rows` over a `w`-cell window: home, each line written
/// over the old one and the rest of it cleared, then everything below cleared.
///
/// Between `?2026h` and `?2026l` a terminal that knows synchronized output
/// shows the whole frame at once; one that does not ignores both, and still
/// never sees a cleared screen, because a cell is only ever written over.
/// Automatic wrap is off for the frame, so a window narrowed after its size
/// was read cuts a line instead of folding it, and each line is placed by its
/// row number, so one made shorter does not scroll.
fn paint(rows: &[Row], w: usize) -> String {
    let mut out = String::from("\x1b[?2026h\x1b[?7l\x1b[H");
    // The last cell of a line is left to the clear: a glyph written there
    // leaves the cursor on it, and the clear would take it away again.
    let room = w.saturating_sub(1);
    for (y, (line, ground)) in rows.iter().enumerate() {
        if y > 0 {
            out.push_str(&format!("\x1b[{};1H", y + 1));
        }
        let mut used = 0;
        for span in &line.spans {
            let (text, cells) = tui::task_row::head(&span.content, room - used);
            out.push_str(&sgr(ground.patch(span.style)));
            out.push_str(text);
            used += cells;
        }
        out.push_str(&sgr(*ground));
        out.push_str(&" ".repeat(room - used));
        out.push_str("\x1b[K");
    }
    out.push_str("\x1b[J\x1b[0m\x1b[?7h\x1b[?2026l");
    out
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

/// One whole frame for a `w` x `h` window.
fn frame(ctx: &Ctx, view: &View, now: Timestamp, (w, h): (u16, u16)) -> String {
    paint(&rows(ctx, view, now, w.into(), h.into()), w.into())
}

/// Draw `view`, then again whenever the queue, the window or the words on
/// screen change, until the reader leaves (`Ok`) or the daemon refuses.
///
/// `size` and `now` are read before every frame, never once at the start.
/// `write` answers whether the terminal is still there. A frame whose bytes
/// are the ones already on screen is not written, unless the window changed
/// size under it.
pub(super) fn follow(
    ctx: &Ctx,
    mut view: View,
    updates: &Receiver<Update>,
    mut size: impl FnMut() -> (u16, u16),
    mut now: impl FnMut() -> Timestamp,
    mut write: impl FnMut(&str) -> bool,
) -> Result<(), String> {
    let mut drawn: Option<((u16, u16), i64, String)> = None;
    let mut fresh = true;
    loop {
        let (at, t) = (size(), now());
        // The words move with the clock at a second's resolution at most.
        let due = drawn
            .as_ref()
            .is_none_or(|(s, sec, _)| *s != at || *sec != t.as_second());
        if fresh || due {
            let bytes = frame(ctx, &view, t, at);
            let same = drawn
                .as_ref()
                .is_some_and(|(s, _, b)| *s == at && *b == bytes);
            if !same && !write(&bytes) {
                return Ok(());
            }
            drawn = Some((at, t.as_second(), bytes));
            fresh = false;
        }
        let mut next = match updates.recv_timeout(TICK) {
            Ok(u) => Some(u),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        // A burst of pushes is one frame: the last answer holds them all.
        while let Some(u) = next {
            fresh = true;
            match u {
                Update::Queue { result, note } => {
                    view = View {
                        result,
                        note,
                        read: now(),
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
