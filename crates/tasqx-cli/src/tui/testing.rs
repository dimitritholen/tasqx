//! What the screen loops run on in a test: a backend that records every byte
//! a session writes (so a test can say no screen left the alternate screen),
//! and a script of events on a clock of its own.

mod ascii;
pub(crate) mod harbor;
mod key_strip;
mod key_table;
mod recording;
mod script;
mod slow;

pub(crate) use ascii::{assert_ascii, assert_scrolled_ascii, ASCII, SIZES};
pub(crate) use key_strip::{assert_strip_is_whole, strip};
pub(crate) use key_table::{assert_table_agrees, Input};
pub(crate) use recording::Recording;
pub(crate) use script::Script;
pub(crate) use slow::Slow;

/// The slate ground a screen drawn in truecolor must show (D301): every
/// cell on the canvas, the band or the strip and none on the terminal's
/// own; the selected band, dark-on-mint and bold, across `band` cells of
/// row `selected`; and the key strip's ground across the whole of row
/// `strip`. Returns the screen's text, for a failure message.
pub(crate) fn assert_slate_ground(
    buf: &ratatui::buffer::Buffer,
    selected: u16,
    band: std::ops::Range<u16>,
    strip: u16,
) {
    use ratatui::style::{Color, Modifier};
    let canvas = Color::Rgb(0x10, 0x1b, 0x22);
    let mint = Color::Rgb(0x9c, 0xe7, 0xd4);
    let keys = Color::Rgb(0x1d, 0x2c, 0x37);
    // The selected task's context line (`surface.context`, D312).
    let context = Color::Rgb(0x1a, 0x35, 0x3d);
    let area = buf.area();
    let text: String = (0..area.height)
        .map(|y| {
            let row: String = (0..area.width).map(|x| buf[(x, y)].symbol()).collect();
            row + "\n"
        })
        .collect();
    for y in 0..area.height {
        for x in 0..area.width {
            let bg = buf[(x, y)].bg;
            assert!(
                [canvas, mint, keys, context].contains(&bg),
                "({x},{y}) is on {bg:?}, not the slate ground:\n{text}"
            );
        }
    }
    for x in band {
        let c = &buf[(x, selected)];
        assert_eq!(c.bg, mint, "({x},{selected}) is not on the band:\n{text}");
        assert_eq!(c.fg, Color::Rgb(0x0c, 0x24, 0x24), "({x},{selected})");
        assert!(c.modifier.contains(Modifier::BOLD), "({x},{selected})");
    }
    for x in 0..area.width {
        assert_eq!(
            buf[(x, strip)].bg,
            keys,
            "({x},{strip}) is off the strip:\n{text}"
        );
    }
}
