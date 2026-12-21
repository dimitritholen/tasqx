//! The box itself: borders, rules and cells of a fixed width.

use super::card_text::{fit, width};

/// Which glyphs draw the card's box.
///
/// [`Borders::Ascii`] is not a downgrade for old terminals — this output is
/// never drawn to a terminal. It is for the destinations that mangle
/// box-drawing characters: a proportional font that gives `─` a different
/// advance than a space, a plain-text email, a diff viewer that renders the
/// card in a font with no box-drawing coverage at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Borders {
    /// `┌─┬┐│├┼┤└┴┘` — the one to reach for, and correct wherever a monospaced
    /// font with box-drawing coverage renders it.
    Unicode,
    /// `+`, `-` and `|`, which every font has had since before Unicode.
    Ascii,
}

/// The eleven glyphs of one border style, named by position: `t`op, `m`iddle,
/// `b`ottom × `l`eft, `j`oin, `r`ight, plus the horizontal fill and the
/// vertical. Resolved once per card so no row re-decides the style.
pub(super) struct Glyphs {
    pub(super) tl: char,
    pub(super) tj: char,
    pub(super) tr: char,
    pub(super) ml: char,
    pub(super) mj: char,
    pub(super) mr: char,
    pub(super) bl: char,
    pub(super) bj: char,
    pub(super) br: char,
    h: char,
    v: char,
}

impl Borders {
    pub(super) fn glyphs(self) -> Glyphs {
        match self {
            Borders::Unicode => Glyphs {
                tl: '┌',
                tj: '┬',
                tr: '┐',
                ml: '├',
                mj: '┼',
                mr: '┤',
                bl: '└',
                bj: '┴',
                br: '┘',
                h: '─',
                v: '│',
            },
            Borders::Ascii => Glyphs {
                tl: '+',
                tj: '+',
                tr: '+',
                ml: '+',
                mj: '+',
                mr: '+',
                bl: '+',
                bj: '+',
                br: '+',
                h: '-',
                v: '|',
            },
        }
    }
}

/// How many display cells one card line occupies, borders included.
///
/// 72 rather than 80: the card is pasted into places that indent it — a
/// blockquote, a nested list, a code fence inside a comment already inset — and
/// the eight cells of slack are what keep it from wrapping there. Every line of
/// [`task_card`](super::task_card) is exactly this wide, which is the property that makes it a
/// box at all.
pub const CARD_WIDTH: usize = 72;

/// Cells of TEXT in the label column (the column is this plus one space each
/// side). A label longer than this is cut rather than allowed to push the
/// border, because a card with one long line is no longer a box.
const LABEL_TEXT: usize = 11;

/// Cells of text in the value column, and therefore the width every value is
/// wrapped to.
pub(super) const VALUE_TEXT: usize = 54;

const LABEL_CELL: usize = LABEL_TEXT + 2;

const VALUE_CELL: usize = VALUE_TEXT + 2;

/// The geometry, checked at compile time rather than trusted to the three
/// constants above staying in step: a card whose rules and rows disagree by one
/// cell is the one defect this module cannot recover from at runtime.
const _: () = assert!(1 + LABEL_CELL + 1 + VALUE_CELL + 1 == CARD_WIDTH);

/// One row: a label, and the value already wrapped into value-column lines.
///
/// The lines are computed before anything is drawn so a row can be dropped for
/// being empty without the border logic knowing what kind of row it was. `lines`
/// is never empty — an empty vec would silently delete a row that passed the
/// "has content" test.
pub(super) struct Row {
    pub(super) label: String,
    pub(super) lines: Vec<String>,
}

/// One horizontal rule, `CARD_WIDTH` cells wide.
pub(super) fn rule(g: &Glyphs, left: char, join: char, right: char) -> String {
    let mut s = String::new();
    s.push(left);
    for _ in 0..LABEL_CELL {
        s.push(g.h);
    }
    s.push(join);
    for _ in 0..VALUE_CELL {
        s.push(g.h);
    }
    s.push(right);
    s.push('\n');
    s
}

/// One row, one line per wrapped value line. The label is written once; a
/// continuation leaves the label column blank, which is what makes a wrapped
/// value read as one value rather than as several unlabelled rows.
pub(super) fn write_row(out: &mut String, g: &Glyphs, row: &Row) {
    for (i, line) in row.lines.iter().enumerate() {
        let label = if i == 0 { row.label.as_str() } else { "" };
        out.push(g.v);
        out.push_str(&cell(label, LABEL_TEXT));
        out.push(g.v);
        out.push_str(&cell(line, VALUE_TEXT));
        out.push(g.v);
        out.push('\n');
    }
}

/// One column: a space, the text padded (or cut) to `text_width` cells, a
/// space.
///
/// The padding is computed from the MEASURED width and the text is cut to fit
/// before it is measured, which together are why a line can be neither short
/// nor long. This is the invariant's last line of defence: the wrapper in `card_text.rs`
/// counts cells char by char, and a grapheme cluster whose parts measure wider
/// than the cluster does would otherwise leave a line a cell adrift.
fn cell(text: &str, text_width: usize) -> String {
    let text = fit(text, text_width);
    let pad = text_width.saturating_sub(width(&text));
    let mut s = String::with_capacity(text_width + 2);
    s.push(' ');
    s.push_str(&text);
    for _ in 0..pad {
        s.push(' ');
    }
    s.push(' ');
    s
}
