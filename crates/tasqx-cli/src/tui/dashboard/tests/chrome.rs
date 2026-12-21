//! The rules, corners and tees, and that each panel is drawn where the layout put it.

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use super::{all_panels, all_text, app, ascii_caps, caps, cell_text, draw_at, SIZES};
use crate::tui::dashboard::chrome::{interior, left_chrome, rule_label};
use crate::tui::dashboard::draw::draw_panel;
use crate::tui::dashboard::model::PanelId;
use crate::{render, theme};

/// (1) Each panel's rule is at the exact position the layout gave it.
///
/// Equality of a slice at a computed position, not a `contains` over the screen:
/// a substring match is satisfied by a rule drawn at the wrong row or in the
/// wrong column, which is precisely the drift being guarded.
#[test]
fn every_panel_draws_its_rule_where_the_layout_put_it() {
    for (w, h) in SIZES {
        let a = app();
        let buf = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        for p in &screen.panels {
            let id = if p.id == PanelId::Slot {
                a.focus()
            } else {
                p.id
            };
            let label = rule_label(id, id == a.focus(), true);
            let x0 = left_chrome(p) + 1;
            let got = cell_text(&buf, x0, p.y, render::width(&label) as u16, 1);
            assert_eq!(
                got,
                label,
                "{w}x{h}: {:?}'s rule is not at ({x0}, {}):\n{}",
                p.id,
                p.y,
                all_text(&buf)
            );
        }
    }
}

/// (2) Nothing is drawn that the layout did not place — the half (1) is blind
/// to, because a per-placement check never looks at a panel that has no
/// placement.
#[test]
fn no_panel_is_drawn_that_the_layout_did_not_place() {
    for (w, h) in SIZES {
        let a = app();
        let buf = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        for id in all_panels() {
            // Positional, not a free-text census: a hostile task title spelling
            // `──8─ TOKENS ` in a body row would forge a header that a
            // whole-buffer search counts.
            // Both spellings: the focused panel's rule carries the marker, so a
            // needle built only from the unfocused form would miss it and
            // report the focused panel as never drawn.
            let plain = rule_label(id, false, true);
            let marked = rule_label(id, true, true);
            let drawn = screen
                .panels
                .iter()
                .filter(|p| {
                    let row = cell_text(&buf, p.x, p.y, p.w, 1);
                    row.contains(plain.trim_end_matches(['─', ' ']))
                        || row.contains(marked.trim_end_matches(['─', ' ']))
                })
                .count();
            let placed = usize::from(
                screen.placement(id).is_some() || (id == a.focus() && screen.has_slot()),
            );
            assert_eq!(
                drawn,
                placed,
                "{w}x{h}: {id:?} drawn {drawn} times, placed {placed}:\n{}",
                all_text(&buf)
            );
        }
    }
}

/// (3) A panel paints only inside its own rectangle.
///
/// One panel at a time onto a blank buffer. Differential ownership over the
/// finished screen cannot work: a ratatui Buffer records the last writer per
/// cell and not who wrote it, so an overflow is repainted by whatever is drawn
/// next and disappears.
#[test]
fn a_panel_paints_only_inside_its_own_rectangle() {
    let th = theme::load("nord", None);
    for (w, h) in SIZES {
        let a = app();
        let screen = a.screen(w, h).unwrap();
        for p in &screen.panels {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| draw_panel(p, &a, &th, &caps(), f)).unwrap();
            let buf = term.backend().buffer().clone();
            let inner = interior(p);
            for y in 0..h {
                for x in 0..w {
                    if buf[(x, y)].symbol() == " " {
                        continue;
                    }
                    assert!(
                        x >= inner.x
                            && x < inner.x + inner.width
                            && y >= inner.y
                            && y < inner.y + inner.height,
                        "{w}x{h}: {:?} painted ({x},{y}) outside its interior {inner:?}",
                        p.id
                    );
                }
            }
        }
    }
}

/// (4) The body inside each rectangle is the body of the panel the layout put
/// there — not merely *a* body.
///
/// Added after a bite-check found (2) blind to half the drift it claimed to
/// cover: (2) censuses rule labels, and rules are drawn by the chrome pass, so
/// a stray `draw_panel` overwriting a neighbour's body left every other
/// assertion green. Comparing each rect against a solo render of the panel that
/// belongs there is what closes it.
#[test]
fn the_body_in_each_rect_is_the_panel_the_layout_placed_there() {
    let th = theme::load("nord", None);
    for (w, h) in SIZES {
        let a = app();
        let full = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        for p in &screen.panels {
            let mut solo = Terminal::new(TestBackend::new(w, h)).unwrap();
            solo.draw(|f| draw_panel(p, &a, &th, &caps(), f)).unwrap();
            let solo = solo.backend().buffer().clone();
            let inner = interior(p);
            assert_eq!(
                cell_text(&full, inner.x, inner.y, inner.width, inner.height),
                cell_text(&solo, inner.x, inner.y, inner.width, inner.height),
                "{w}x{h}: the body at {:?}'s rect is not what {:?} draws:\n{}",
                p.id,
                p.id,
                all_text(&full)
            );
        }
    }
}

/// The chrome and the layout must agree about where a panel ends, or a seam
/// glyph lands in the middle of a task title on every row.
#[test]
fn every_panel_ends_on_a_seam_or_the_frame_edge() {
    for (w, h) in SIZES {
        let a = app();
        let buf = draw_at(&a, w, h, &caps());
        for p in &a.screen(w, h).unwrap().panels {
            let x = p.x + p.w - 1;
            for y in p.y + 1..p.y + p.h {
                assert_eq!(
                    buf[(x, y)].symbol(),
                    "│",
                    "{w}x{h}: {:?} does not end on a vertical at ({x},{y}):\n{}",
                    p.id,
                    all_text(&buf)
                );
            }
        }
    }
}

/// The junction glyph is a function of BOTH neighbours, which is the whole
/// reason chrome is composited at screen level rather than by each panel.
#[test]
fn a_junction_reflects_the_panels_on_both_sides_of_it() {
    let a = app();
    let buf = draw_at(&a, 160, 44, &caps());
    let screen = a.screen(160, 44).unwrap();
    let burndown = screen.placement(PanelId::Burndown).unwrap();
    let seam = burndown.x + burndown.w - 1;

    // The metrics band's rule: a seam starts under it, so it tees down.
    assert_eq!(
        buf[(seam, burndown.y)].symbol(),
        "┬",
        "the band's rule must tee downward at the seam:\n{}",
        all_text(&buf)
    );
    // The closing rule tees back up.
    assert_eq!(
        buf[(seam, screen.rule_y)].symbol(),
        "┴",
        "the closing rule must tee upward at the seam"
    );
    // The frame's own corners.
    assert_eq!(buf[(0, 0)].symbol(), "┌");
    assert_eq!(buf[(159, 0)].symbol(), "┐");
    assert_eq!(buf[(0, screen.rule_y)].symbol(), "└");
    assert_eq!(buf[(159, screen.rule_y)].symbol(), "┘");
}

/// A rule between two full-width bands meets the frame in a tee at both ends.
#[test]
fn a_rule_between_bands_tees_into_the_frame() {
    let a = app();
    let buf = draw_at(&a, 160, 44, &caps());
    let screen = a.screen(160, 44).unwrap();
    let y = screen.placement(PanelId::Projects).unwrap().y;
    assert_eq!(buf[(0, y)].symbol(), "├", "{}", all_text(&buf));
    assert_eq!(buf[(159, y)].symbol(), "┤", "{}", all_text(&buf));
}

/// A terminal that cannot draw box glyphs gets ASCII — and the substitutes must
/// actually be there, not merely the originals absent.
#[test]
fn a_non_unicode_terminal_gets_ascii_chrome() {
    let a = app();
    let text = all_text(&draw_at(&a, 80, 24, &ascii_caps()));
    for bad in [
        '─', '│', '├', '┤', '┬', '┴', '┼', '┌', '┐', '└', '┘', '▶', '▸', '█', '▇',
    ] {
        assert!(
            !text.contains(bad),
            "Unicode {bad:?} leaked into ASCII mode:\n{text}"
        );
    }
    assert!(text.contains('+'), "ASCII corners must be drawn:\n{text}");
    assert!(text.contains('-'), "ASCII rules must be drawn");
    assert!(text.contains('|'), "ASCII verticals must be drawn");
}

/// A resize below the layout floor must not blank the frame (#201). The
/// initial `dashboard_refusal` only guards the FIRST frame; a SIGWINCH after
/// the alternate screen is already entered lands here instead, and an empty
/// frame with the keyboard still live reads as a hang rather than a small
/// window.
#[test]
fn a_frame_under_the_floor_draws_a_message_instead_of_blanking() {
    let a = app();
    let text = all_text(&draw_at(&a, 40, 10, &caps()));
    assert!(
        text.contains("40x10"),
        "the message must name the terminal's actual size:\n{text}"
    );
    assert!(
        text.contains("56x14"),
        "the message must name the floor the terminal fell under:\n{text}"
    );
    assert!(
        !text.trim().is_empty(),
        "the frame must not be entirely blank"
    );
}
