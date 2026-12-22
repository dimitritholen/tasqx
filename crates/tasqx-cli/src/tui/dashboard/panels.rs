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

mod activity;
mod bars;
mod burndown;
mod effort;
mod fit;
mod projects;
mod pulse;
mod status;
mod styles;
mod tasks;
mod tasks_window;
mod tiles;
mod tokens;

use ratatui::layout::Size;
use ratatui::text::{Line, Span};

use super::model::{Dashboard, PanelId};
use crate::theme::{Caps, Theme};
use crate::tui::reader::{Card, Origin, Paper, Sheet};
use activity::activity_body;
use burndown::burndown_body;
use effort::effort_body;
use fit::clip;
use projects::projects_body;
use pulse::pulse_body;
use styles::{styles, Styles};
use tasks::{tasks_body, tasks_open};
use tokens::tokens_body;

pub use status::status_line;
pub use tasks::{tasks_range, Seen};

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

/// The open task: its answer, where the reader put themselves in its text, what
/// the last frame showed of it, and what it is drawn with.
pub(super) struct Open<'a> {
    pub(super) card: &'a Card,
    pub(super) origin: Origin,
    pub(super) last: Seen,
    pub(super) paper: Paper<'a>,
}

impl Open<'_> {
    /// Where the reader put themselves, for a text laid out as `now` on
    /// `sheet`. Other lines on the sheet the last frame used are another text,
    /// which a refresh brought: the reader is where that frame left them
    /// (review of #68). On another sheet it is a resize, and the origin stays.
    fn origin_in(&self, sheet: Sheet, now: (usize, usize)) -> Origin {
        let last = &self.last;
        if last.sheet != Some(sheet) || last.lines == now.0 {
            return self.origin;
        }
        let shown = Origin {
            line: last.at,
            laid: (last.lines, last.view),
        };
        shown.moved_to(now)
    }
}

/// The TASKS panel with the task under the cursor open, what of it is on
/// screen, and where the reader put themselves.
pub(super) fn open_tasks(
    dash: &Dashboard,
    size: Size,
    cursor: Cursor,
    open: &Open,
) -> (Vec<Line<'static>>, Seen, Origin) {
    let ctx = PanelCtx {
        s: styles(open.paper.theme, open.paper.caps),
        w: size.width as usize,
        height: size.height,
        theme: open.paper.theme,
        caps: open.paper.caps,
        braille: false,
    };
    tasks_open(dash, &ctx, cursor, open)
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
