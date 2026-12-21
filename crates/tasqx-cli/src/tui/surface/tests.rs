//! The canvas, the band and the strip, at every colour depth.

use super::*;
use crate::theme::{Rgb, Style};
use crate::tui::tests::{caps, draw_with, slate, slate_with};
use crate::tui::viewport::line_at;

/// The canvas reaches every cell, and a word drawn after it with a
/// foreground alone keeps the canvas under it.
#[test]
fn the_canvas_paints_every_cell_and_a_word_keeps_it() {
    use ratatui::text::Span;
    let buf = draw_with(&slate(), |s, f| {
        s.paint_canvas(f);
        let a = f.area();
        let accent = ratatui::style::Style::default().fg(Color::Rgb(1, 2, 3));
        line_at(f, a, 1, 0, vec![Span::styled("word", accent)]);
    });
    let ground = Color::Rgb(0x10, 0x1b, 0x22);
    for y in 0..3 {
        for x in 0..12 {
            assert_eq!(buf[(x, y)].bg, ground, "({x},{y})");
        }
    }
    assert_eq!(buf[(0, 1)].fg, Color::Rgb(1, 2, 3));
    assert_eq!(buf[(5, 1)].fg, Color::Rgb(0xeb, 0xef, 0xf0), "body text");
}

/// The selected band runs the row's whole width and puts its own
/// foreground and bold over every word on it: the overdue colour does not
/// survive on the mint.
#[test]
fn the_selected_band_overrides_every_colour_on_its_row() {
    use ratatui::text::Span;
    let buf = draw_with(&slate(), |s, f| {
        s.paint_canvas(f);
        let a = f.area();
        let hot = ratatui::style::Style::default().fg(Color::Rgb(0xff, 0xb4, 0x9a));
        line_at(f, a, 1, 0, vec![Span::raw("> "), Span::styled("late", hot)]);
        s.paint_selected(
            f,
            ratatui::layout::Rect {
                y: 1,
                height: 1,
                ..a
            },
        );
    });
    for x in 0..12 {
        assert_eq!(buf[(x, 1)].bg, Color::Rgb(0x9c, 0xe7, 0xd4), "x {x}");
        assert_eq!(buf[(x, 1)].fg, Color::Rgb(0x0c, 0x24, 0x24), "x {x}");
        assert!(buf[(x, 1)].modifier.contains(Modifier::BOLD), "x {x}");
    }
    assert_eq!(buf[(0, 0)].bg, Color::Rgb(0x10, 0x1b, 0x22));
}

/// A theme that paints no ground draws exactly what it drew before: no
/// background, and no style at all on cells that hold nothing.
#[test]
fn a_theme_on_the_terminals_ground_paints_nothing() {
    use ratatui::text::Span;
    let nord = crate::theme::builtin("nord").unwrap();
    let buf = draw_with(&nord, |s, f| {
        s.paint_canvas(f);
        let a = f.area();
        s.paint_strip(
            f,
            ratatui::layout::Rect {
                y: 2,
                height: 1,
                ..a
            },
        );
        line_at(f, a, 1, 0, vec![Span::raw("row")]);
        s.paint_selected(
            f,
            ratatui::layout::Rect {
                y: 1,
                height: 1,
                ..a
            },
        );
    });
    let blank = ratatui::buffer::Cell::default().style();
    for y in 0..3 {
        for x in 0..12 {
            assert_eq!(buf[(x, y)].style(), blank, "({x},{y})");
        }
    }
    let spans = vec![Span::raw("a")];
    let s = Surface::of(&nord, &caps(ColorDepth::Truecolor, true));
    assert_eq!(band(spans.clone(), s.selected, 10), spans);
}

/// `band` patches each span and pads to the width, for a panel that
/// returns lines rather than drawing them.
#[test]
fn a_band_patches_each_span_and_runs_the_width() {
    use ratatui::text::Span;
    let s = Surface::of(&slate(), &caps(ColorDepth::Truecolor, true));
    let warn = ratatui::style::Style::default().fg(Color::Rgb(0xf4, 0xcf, 0x82));
    let got = band(
        vec![Span::raw("> "), Span::styled("blocked", warn)],
        s.selected,
        12,
    );
    let text: String = got.iter().map(|sp| sp.content.as_ref()).collect();
    assert_eq!(text, "> blocked   ");
    for sp in &got {
        assert_eq!(sp.style.fg, Some(Color::Rgb(0x0c, 0x24, 0x24)), "{sp:?}");
        assert_eq!(sp.style.bg, Some(Color::Rgb(0x9c, 0xe7, 0xd4)), "{sp:?}");
    }
}

/// At 256 and 16 colours the mint band and its dark words are still two
/// colours, and so is every other pair a screen paints, the key on its
/// strip included: a pair that folds into one colour is drawn in the
/// terminal's own, bold, never invisible.
#[test]
fn every_slate_surface_pair_stays_two_colours_or_drops_to_bold() {
    for name in ["slate", "slate-light"] {
        let th = crate::theme::builtin(name).unwrap();
        for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
            let s = Surface::of(&th, &caps(depth, true));
            let pairs = [
                ("canvas", s.canvas),
                ("selected", s.selected),
                ("keys", s.keys),
                ("key", s.key),
            ];
            for (role, st) in pairs {
                match (st.fg, st.bg) {
                    (Some(Color::Reset), Some(Color::Reset)) => assert!(
                        st.add_modifier.contains(Modifier::BOLD),
                        "{name} {role} {depth:?} collapsed without emphasis"
                    ),
                    (Some(fg), Some(bg)) => assert_ne!(fg, bg, "{name} {role} {depth:?}"),
                    other => panic!("{name} {role} {depth:?}: half a pair {other:?}"),
                }
            }
        }
    }
}

/// A selected pair that is one colour (a user file that set the band's
/// words to its own ground) is drawn in the terminal's own colours, bold,
/// on both paths: laid over a painted row, and patched into a panel's
/// line. The band used to keep the canvas's colours under its bold, and
/// `band` dropped it whole, bold included.
#[test]
fn a_collapsed_band_resets_to_the_terminals_colours_and_stays_bold() {
    use ratatui::text::Span;
    let th = slate_with("surface.selected = { fg = \"#9ce7d4\" }\n");
    let buf = draw_with(&th, |s, f| {
        s.paint_canvas(f);
        let a = f.area();
        line_at(f, a, 1, 0, vec![Span::raw("row")]);
        s.paint_selected(
            f,
            ratatui::layout::Rect {
                y: 1,
                height: 1,
                ..a
            },
        );
    });
    for x in 0..12 {
        let c = &buf[(x, 1)];
        assert_eq!((c.fg, c.bg), (Color::Reset, Color::Reset), "x {x}");
        assert!(c.modifier.contains(Modifier::BOLD), "x {x}");
    }
    assert_eq!(buf[(0, 0)].bg, Color::Rgb(0x10, 0x1b, 0x22));

    let s = Surface::of(&th, &caps(ColorDepth::Truecolor, true));
    let got = band(vec![Span::raw("a")], s.selected, 4);
    let text: String = got.iter().map(|sp| sp.content.as_ref()).collect();
    assert_eq!(text, "a   ");
    for sp in &got {
        assert_eq!(sp.style.fg, Some(Color::Reset), "{sp:?}");
        assert_eq!(sp.style.bg, Some(Color::Reset), "{sp:?}");
        assert!(sp.style.add_modifier.contains(Modifier::BOLD), "{sp:?}");
    }
}

/// `NO_COLOR` keeps bold and underline and drops everything else, dim
/// included (§8, #234 item 7) — on a screen as on the printed path, so a
/// `mono` screen does not dim what `list` prints plain.
#[test]
fn no_color_drops_dim_on_a_screen_too() {
    let s = Style {
        dim: true,
        ..Style::fg(Rgb::new(1, 2, 3)).bold()
    };
    let none = rt_style(s, &caps(ColorDepth::None, true));
    assert!(!none.add_modifier.contains(Modifier::DIM), "{none:?}");
    assert!(none.add_modifier.contains(Modifier::BOLD));
}

/// The TUI must render through the theme at the terminal's real depth, not
/// pick colors of its own. A truecolor style quantized differently here than
/// in `Style::paint` would make the live preview show colors the printed
/// output never produces — which would make the preview actively misleading
/// rather than merely decorative.
#[test]
fn styles_quantize_to_the_same_color_the_sgr_printer_picks() {
    let rgb = Rgb::new(0x88, 0xc0, 0xd0);
    let s = Style::fg(rgb).bold();

    let true_ = rt_style(s, &caps(ColorDepth::Truecolor, true));
    assert_eq!(true_.fg, Some(Color::Rgb(0x88, 0xc0, 0xd0)));
    assert!(true_.add_modifier.contains(Modifier::BOLD));

    // The indexed forms must agree with the printer's own quantization.
    let i256 = rt_style(s, &caps(ColorDepth::Ansi256, true));
    assert_eq!(i256.fg, Some(Color::Indexed(rgb.to_xterm256())));
    let i16 = rt_style(s, &caps(ColorDepth::Ansi16, true));
    assert_eq!(i16.fg, Some(Color::Indexed(rgb.to_ansi16())));
    assert!(
        rgb.to_ansi16() < 16,
        "an ANSI16 index must stay in the basic range"
    );

    // NO_COLOR drops color and keeps emphasis, exactly as `Style::paint` does.
    let none = rt_style(s, &caps(ColorDepth::None, true));
    assert_eq!(none.fg, None, "NO_COLOR must not colour the TUI");
    assert!(
        none.add_modifier.contains(Modifier::BOLD),
        "emphasis survives NO_COLOR"
    );
}
