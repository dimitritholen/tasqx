//! A printed line keeps its text and its styles on a screen.

use super::*;
use crate::theme::{ColorDepth, Rgb, Style};
use crate::tui::surface::rt_style;
use crate::tui::tests::{caps, draw_with, slate_with};
use crate::tui::viewport::line_at;

/// `painted_line` is the seam between the printed renderers and the
/// screen that shows them (D124). It must read back every style the
/// painter writes, as the style `rt_style` would have drawn directly, or
/// `pick` would draw `list`'s rows in colours `list` never prints.
///
/// The one deliberate difference is `dim` under `NO_COLOR`: the painter
/// drops it there (#234 item 7, §8's degradation table), and the seam
/// follows the painter, because the printed output is the reference.
#[test]
fn every_role_crosses_into_the_screen_as_the_style_it_was_painted() {
    use ratatui::text::Span;
    let depths = [
        ColorDepth::Truecolor,
        ColorDepth::Ansi256,
        ColorDepth::Ansi16,
        ColorDepth::None,
    ];
    for name in crate::theme::BUILTINS {
        let th = crate::theme::load(name, None);
        let mut styles: Vec<(String, Style)> = th
            .role_names()
            .into_iter()
            .map(|r| (r.clone(), th.role(&r)))
            .collect();
        for t in [0.0, 0.5, 1.0] {
            styles.push((format!("ramp {t}"), th.ramp_style(t)));
            styles.push((format!("ramp {t} bold"), th.ramp_style(t).bold()));
        }
        for depth in depths {
            let c = caps(depth, true);
            for (role, style) in &styles {
                let mut painted = *style;
                if depth == ColorDepth::None {
                    painted.dim = false;
                }
                // A bold the depth drops is also taken off what the
                // style is laid over (`sub_modifier`); painted text is
                // reset after every span, so it has nothing to take it
                // off and the two draw the same.
                let want = rt_style(painted, &c);
                let want = ratatui::style::Style {
                    sub_modifier: Modifier::empty(),
                    ..want
                };
                let got = painted_line(&style.paint("cell", &c));
                assert_eq!(
                    got.spans,
                    vec![Span::styled("cell", want)],
                    "{name} {role} at {depth:?}"
                );
            }
        }
    }
}

/// Text is kept and styles end where the painter resets them; a byte that
/// is not the painter's own is never drawn.
#[test]
fn a_painted_line_keeps_its_text_and_drops_foreign_escapes() {
    let c = caps(ColorDepth::Truecolor, true);
    let accent = Style::fg(Rgb::new(1, 2, 3)).bold();
    let line = painted_line(&format!("a {} b\x1b[2Jc\x07", accent.paint("x", &c)));
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, "a x bc");
    assert_eq!(line.spans[1].style.fg, Some(Color::Rgb(1, 2, 3)));
    assert_eq!(line.spans[2].style, ratatui::style::Style::default());
}

/// Any escape that is not the painter's own SGR is dropped whole, not
/// just its ESC byte: an OSC title, a private CSI, a charset switch.
#[test]
fn a_foreign_escape_is_dropped_whole() {
    let line = painted_line("a\x1b]0;evil\x07b\x1b[?25hc\x1b(Bd\x1b]2;t\x1b\\e");
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, "abcde");
}

/// A collapsed pair printed by the shared renderer (`Style::paint`, read
/// back by `painted_line`, as pick draws `list`'s rows) resets the ground
/// under it, as `rt_style` does: bold alone kept the canvas's colours.
#[test]
fn a_collapsed_printed_span_resets_the_ground_it_lands_on() {
    let th = slate_with("surface.selected = { fg = \"#9ce7d4\" }\n");
    let printed = th
        .role("surface.selected")
        .paint("row", &caps(ColorDepth::Truecolor, true));
    let line = painted_line(&printed);
    let st = line.spans[0].style;
    assert_eq!(
        (st.fg, st.bg),
        (Some(Color::Reset), Some(Color::Reset)),
        "{printed:?}"
    );
    assert!(st.add_modifier.contains(Modifier::BOLD));
    let buf = draw_with(&th, |s, f| {
        s.paint_canvas(f);
        let a = f.area();
        line_at(f, a, 1, 0, line.spans.clone());
    });
    assert_eq!(buf[(0, 1)].bg, Color::Reset);
    assert_eq!(buf[(5, 1)].bg, Color::Rgb(0x10, 0x1b, 0x22));
}
