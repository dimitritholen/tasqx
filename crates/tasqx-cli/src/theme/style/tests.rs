//! The escapes at each colour depth.

use super::*;

use crate::theme::builtin::builtin;
use crate::theme::caps::{Caps, ColorDepth};
use crate::theme::rgb::Rgb;
use crate::theme::test_support::hex;

fn caps(depth: ColorDepth, ansi: bool) -> Caps {
    Caps {
        depth,
        ansi,
        unicode: true,
    }
}

#[test]
fn truecolor_emits_24bit_escape() {
    let s = Style::fg(Rgb::new(0x88, 0xc0, 0xd0));
    let out = s.paint("x", &caps(ColorDepth::Truecolor, true));
    assert!(out.contains("\x1b[38;2;136;192;208m"), "{out:?}");
}

#[test]
fn ansi256_emits_indexed_escape() {
    let s = Style::fg(Rgb::new(0x88, 0xc0, 0xd0));
    let out = s.paint("x", &caps(ColorDepth::Ansi256, true));
    assert!(out.contains("\x1b[38;5;"), "{out:?}");
    assert!(!out.contains("38;2;"));
}

#[test]
fn ansi16_emits_basic_escape() {
    let s = Style::fg(Rgb::new(0xbf, 0x61, 0x6a));
    let out = s.paint("x", &caps(ColorDepth::Ansi16, true));
    // basic fg is 3x or 9x, never a 38;2 / 38;5 color.
    assert!(!out.contains("38;2;") && !out.contains("38;5;"), "{out:?}");
    assert!(out.starts_with("\x1b["), "{out:?}");
}

#[test]
fn no_color_emits_zero_color_but_keeps_bold() {
    let s = Style::fg(Rgb::new(0xbf, 0x61, 0x6a)).bold();
    let out = s.paint("x", &caps(ColorDepth::None, true));
    assert!(
        !out.contains("38;2;") && !out.contains("38;5;"),
        "no color: {out:?}"
    );
    assert!(out.contains("\x1b[1m"), "bold kept: {out:?}");
}

/// #234 item 7: `NO_COLOR` (§8's degradation table) names bold/underline
/// as what survives — dim is not on that list, and `paint`'s own doc
/// comment says "color dropped, bold/underline kept (NO_COLOR)". A dim
/// role emitting `ESC[2m` under `NO_COLOR` is a colour-substitute SGR
/// slipping through a filter that was supposed to zero every SGR but the
/// two named ones.
#[test]
fn no_color_drops_dim_along_with_color() {
    let s = Style {
        dim: true,
        ..Default::default()
    };
    let out = s.paint("x", &caps(ColorDepth::None, true));
    assert_eq!(out, "x", "dim must not survive NO_COLOR: {out:?}");
}

#[test]
fn plain_emits_zero_ansi() {
    let s = Style {
        underline: true,
        ..Style::fg(Rgb::new(0xbf, 0x61, 0x6a)).bold()
    };
    let out = s.paint("hello", &Caps::PLAIN);
    assert_eq!(out, "hello");
    assert!(!out.contains('\x1b'));
}

/// Slate's band at 16 colours is black words on xterm's light grey, and
/// bold black is drawn as dark grey there (3.18:1), so the band drops its
/// bold at that depth and the row's marker carries the selection; the
/// words stay black. At truecolor and 256 colours it stays bold.
#[test]
fn a_bold_that_would_brighten_under_the_floor_is_dropped_at_16_colours() {
    let t = builtin("slate").unwrap();
    let band = t.role("surface.selected");
    assert!(band.bold_at(ColorDepth::Truecolor) && band.bold_at(ColorDepth::Ansi256));
    assert!(!band.bold_at(ColorDepth::Ansi16));
    assert_eq!(band.fg_index(ColorDepth::Ansi16), Some(0));
    let c16 = Caps {
        depth: ColorDepth::Ansi16,
        ansi: true,
        unicode: true,
    };
    assert_eq!(band.paint("x", &c16), "\x1b[30;47mx\x1b[0m");
    assert!(
        t.role("overdue").bold_at(ColorDepth::Ansi16),
        "overdue keeps its bold"
    );
}

/// `paint` draws the background too, and a pair that the terminal's
/// palette folds into one colour drops both colours and keeps the words
/// readable in the terminal's own colours, bold.
#[test]
fn paint_draws_the_background_and_drops_a_pair_that_collapses() {
    let s = Style {
        fg: Some(hex("#0c2424")),
        bg: Some(hex("#9ce7d4")),
        ..Default::default()
    };
    let tc = Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    assert_eq!(
        s.paint("x", &tc),
        "\x1b[38;2;12;36;36;48;2;156;231;212mx\x1b[0m"
    );
    // Two greys one step apart are one black on a 16-colour terminal, so
    // the words take the nearest colour that reads on it (D301).
    let close = Style {
        fg: Some(hex("#101010")),
        bg: Some(hex("#141414")),
        ..Default::default()
    };
    let c16 = Caps {
        depth: ColorDepth::Ansi16,
        ..tc
    };
    assert!(!close.collapses(ColorDepth::Ansi16));
    assert_eq!(close.paint("x", &c16), "\x1b[90;40mx\x1b[0m");
    // Words set to their own ground are one colour at any depth: drawn in
    // the terminal's own colours, bold.
    let same = Style {
        fg: Some(hex("#141414")),
        ..close
    };
    assert!(same.collapses(ColorDepth::Truecolor));
    assert_eq!(same.paint("x", &tc), "\x1b[1;39;49mx\x1b[0m");
    let none = Caps {
        depth: ColorDepth::None,
        ..tc
    };
    assert_eq!(s.paint("x", &none), "x");
}
