//! Which sequences are rewritten, and that nothing else is.

use super::*;
use crate::theme::ColorDepth;
use crate::tui::surface::{rt_style, Surface};
use crate::tui::testing;
use crate::tui::tests::{caps, slate};
use crate::tui::viewport::line_at;

/// The writer touches nothing when the terminal is not a 16-colour one:
/// at 256 colours `38;5;3` is sent as written.
#[test]
fn a_basic_sgr_writer_that_is_off_passes_every_byte_through() {
    use std::io::Write;
    let mut w = BasicSgr::off(Vec::new());
    w.write_all(b"a\x1b[38;5;3mb").unwrap();
    assert_eq!(w.into_inner(), b"a\x1b[38;5;3mb");
}

/// A 16-colour terminal is sent basic SGR (30–37, 90–97, 40–47,
/// 100–107), never the indexed `38;5;n` crossterm writes for every
/// colour: a terminal that speaks only the basic codes drops those, and
/// with them the ground slate paints.
#[test]
fn a_16_colour_frame_reaches_the_terminal_as_basic_sgr() {
    use ratatui::text::Span;
    let th = slate();
    let c = caps(ColorDepth::Ansi16, true);
    let mut term = ratatui::Terminal::new(testing::Recording::new(12, 3)).unwrap();
    term.draw(|f| {
        let s = Surface::of(&th, &c);
        s.paint_canvas(f);
        let a = f.area();
        let hot = rt_style(th.role("overdue"), &c);
        line_at(f, a, 1, 0, vec![Span::styled("late", hot)]);
    })
    .unwrap();
    let bytes = String::from_utf8_lossy(&term.backend().bytes()).into_owned();
    assert!(
        !bytes.contains("38;5;") && !bytes.contains("48;5;"),
        "indexed colour reached a 16-colour terminal: {bytes:?}"
    );
    let basic_bg = (40..48)
        .chain(100..108)
        .any(|n| bytes.contains(&format!("[{n}m")) || bytes.contains(&format!(";{n}m")));
    assert!(
        basic_bg,
        "the canvas was not sent as a basic background: {bytes:?}"
    );
}

/// The rewrite holds across writes that split a sequence, and leaves the
/// 256-colour and truecolor forms and plain text alone.
#[test]
fn basic_sgr_rewrites_only_the_sixteen_indexed_colours() {
    use std::io::Write;
    let mut w = BasicSgr::new(Vec::new());
    for part in [
        "a\x1b[38;5;",
        "3;48;5;12mb",
        "\x1b[38;5;200m\x1b[48;2;1;2;3m",
        "\x1b[48;5;8m\x1b[",
        "1mc",
    ] {
        w.write_all(part.as_bytes()).unwrap();
    }
    w.flush().unwrap();
    assert_eq!(
        String::from_utf8(w.into_inner()).unwrap(),
        "a\x1b[33;104mb\x1b[38;5;200m\x1b[48;2;1;2;3m\x1b[100m\x1b[1mc"
    );
}
