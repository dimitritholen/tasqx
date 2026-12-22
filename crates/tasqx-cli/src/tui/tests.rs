//! What the tests of more than one module here use.

use super::Surface;
use crate::theme::{Caps, ColorDepth};

pub(super) fn slate() -> crate::theme::Theme {
    crate::theme::builtin("slate").unwrap()
}

pub(super) fn draw_with(
    th: &crate::theme::Theme,
    f: impl FnOnce(&Surface, &mut ratatui::Frame),
) -> ratatui::buffer::Buffer {
    use ratatui::backend::TestBackend;
    let mut term = ratatui::Terminal::new(TestBackend::new(12, 3)).unwrap();
    let s = Surface::of(th, &caps(ColorDepth::Truecolor, true));
    term.draw(|frame| f(&s, frame)).unwrap();
    term.backend().buffer().clone()
}

pub(super) fn slate_with(roles: &str) -> crate::theme::Theme {
    let src = format!("extends = \"slate\"\n[roles]\n{roles}");
    crate::theme::merge(&slate(), &crate::theme::parse_user_theme(&src).unwrap())
}

pub(super) fn caps(depth: ColorDepth, ansi: bool) -> Caps {
    Caps {
        depth,
        ansi,
        unicode: true,
    }
}

/// `surface.context` pairs of one colour, and the depth they are drawn at.
pub(super) const ONE_COLOUR_BANDS: [(&str, ColorDepth); 4] = [
    (
        "{ fg = \"#ffffff\", bg = \"#ffffff\" }",
        ColorDepth::Truecolor,
    ),
    (
        "{ fg = \"#000000\", bg = \"#000000\" }",
        ColorDepth::Truecolor,
    ),
    (
        "{ fg = \"#ffffff\", bg = \"#ffffff\" }",
        ColorDepth::Ansi256,
    ),
    ("{ fg = \"#000000\", bg = \"#000000\" }", ColorDepth::Ansi16),
];

/// Whether a word in this cell can be read whatever the terminal's own colours
/// are: both of its colours are the terminal's, or both are drawn, 4.5:1 apart.
pub(super) fn is_readable(cell: &ratatui::buffer::Cell) -> bool {
    use crate::theme::Rgb;
    use ratatui::style::Color;
    let drawn = |c: Color| match c {
        Color::Rgb(r, g, b) => Some(Rgb::new(r, g, b)),
        Color::Indexed(i) => Some(Rgb::reference(i)),
        _ => None,
    };
    match (drawn(cell.fg), drawn(cell.bg)) {
        (Some(fg), Some(bg)) => crate::html::contrast_ratio(fg, bg) >= 4.5,
        (None, None) => true,
        _ => false,
    }
}
