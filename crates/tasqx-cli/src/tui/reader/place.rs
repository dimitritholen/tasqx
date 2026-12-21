//! Where the reader goes, and how far the list moves for it.

use ratatui::text::{Line, Span};

/// Below this many lines the blank line over the text goes to the text.
const ROOM_FOR_A_GAP: usize = 4;

/// The reader's lines in a list `height` lines tall.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Place {
    /// Lines of the list that leave at the top.
    pub(crate) shift: usize,
    /// Blank lines between the task and the text.
    pub(crate) gap: usize,
    /// Lines of the text shown at once.
    pub(crate) view: usize,
    /// Every line the reader takes, its blank ones included.
    pub(crate) rows: usize,
}

/// The place of a text of `body` lines under a task that takes `own` lines
/// with `above` lines of the list over it.
///
/// The task keeps its row as long as the lines below it hold the whole text,
/// or half the list. Below that the list moves up by what the text is missing,
/// up to two thirds of the list and never past the task itself: a short text
/// on the last row is read whole, and a task in the middle does not jump. A
/// longer text scrolls inside its lines.
pub(crate) fn place(height: usize, above: usize, own: usize, body: usize) -> Place {
    let wanted = body + 2;
    let below = height.saturating_sub(above + own);
    let most = height.saturating_sub(own);
    let stays = below * 2 >= height;
    let enough = if stays {
        below
    } else {
        (height * 2).div_ceil(3)
    };
    let rows = wanted.min(below.max(enough.min(most)));
    let gap = usize::from(rows >= ROOM_FOR_A_GAP.min(wanted));
    Place {
        shift: rows.saturating_sub(below),
        gap,
        view: body.min(rows - gap),
        rows,
    }
}

/// Where a reader on line `scroll` of a text laid out as `before` (its lines,
/// and how many show) is once it is laid out as `now`: after a resize, or a
/// refresh that changed it.
///
/// A line number means another place in a text wrapped again, so the reader
/// keeps their share of it instead: at the end while they were at the end,
/// and never past where the text can start. Kept as it is, an offset beyond
/// a text that shrank came back when it grew, with no key pressed.
pub(crate) fn anchor(scroll: usize, before: (usize, usize), now: (usize, usize)) -> usize {
    let last = now.0.saturating_sub(now.1);
    if before == now || before.0 == 0 {
        return scroll.min(last);
    }
    let end = before.0.saturating_sub(before.1);
    if end > 0 && scroll >= end {
        return last;
    }
    (scroll * now.0 / before.0).min(last)
}

impl Place {
    /// The reader's lines: `text` from line `scroll`, in the title's column,
    /// with the blank lines around it.
    pub(crate) fn lines(
        &self,
        text: &[Line<'static>],
        scroll: usize,
        indent: usize,
    ) -> Vec<Line<'static>> {
        let first = scroll.min(text.len().saturating_sub(self.view));
        let mut out = vec![Line::default(); self.gap];
        out.extend(text[first..].iter().take(self.view).map(|line| {
            let mut spans = vec![Span::raw(" ".repeat(indent))];
            spans.extend(line.spans.iter().cloned());
            Line::from(spans)
        }));
        out.resize(self.rows, Line::default());
        out
    }
}
