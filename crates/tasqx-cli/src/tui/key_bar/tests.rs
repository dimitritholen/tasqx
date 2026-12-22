//! The ground a key and its words stand on.

use ratatui::style::Color;

use crate::theme::ColorDepth;
use crate::tui::help;
use crate::tui::surface::Surface;
use crate::tui::testing::assert_strip_is_whole;
use crate::tui::tests::{caps, slate_with};

#[test]
fn the_strip_under_the_help_is_whole() {
    assert_strip_is_whole("help", help::KEYS);
    assert_strip_is_whole("help that scrolls", help::SCROLL_KEYS);
}

/// A key is read on the strip: a user file that moves only the strip's
/// ground moves the keys' ground with it, so the strip stays one bar. A
/// key ground the file names itself is kept.
#[test]
fn a_key_sits_on_the_strips_ground_unless_it_names_its_own() {
    let tc = caps(ColorDepth::Truecolor, true);
    let s = Surface::of(&slate_with("surface.keys = { bg = \"#000000\" }\n"), &tc);
    assert_eq!(s.key.bg, Some(Color::Rgb(0, 0, 0)));
    assert_eq!(s.key.fg, Some(Color::Rgb(0x80, 0xe3, 0xce)));
    let s = Surface::of(
        &slate_with("surface.keys = { bg = \"#000000\" }\nsurface.key = { bg = \"#222222\" }\n"),
        &tc,
    );
    assert_eq!(s.key.bg, Some(Color::Rgb(0x22, 0x22, 0x22)));
}

/// A key inherits the strip as the strip is drawn: when the strip's pair
/// folds into one colour and falls back to the terminal's, the keys fall
/// back with it rather than repainting the strip's raw colour.
#[test]
fn a_key_follows_a_strip_that_falls_back_to_the_terminals_colours() {
    let tc = caps(ColorDepth::Truecolor, true);
    let s = Surface::of(&slate_with("surface.keys = { fg = \"#1d2c37\" }\n"), &tc);
    assert_eq!(s.keys.bg, Some(Color::Reset));
    assert_eq!(s.key.bg, Some(Color::Reset));
}
