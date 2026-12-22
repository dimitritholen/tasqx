//! What holds of the frame whatever mode it draws.

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use super::super::tests::{all_text, app, draw_at, in_mode};
use super::render;
use crate::config;
use crate::theme::{self, Caps, ColorDepth};

/// Under `tui::FLOOR` the screen draws the "window too small" lines and
/// nothing else (owner ruling 2026-12-20).
#[test]
fn under_the_floor_the_screen_says_the_window_is_too_small() {
    let a = app();
    let text = all_text(&draw_at(&a, 60, 11));
    assert!(
        text.contains("window too small") && text.contains("60x11 · needs 40x12"),
        "{text}"
    );
    assert!(!all_text(&draw_at(&a, 60, 12)).contains("too small"));
}

/// No Unicode, no `…`, `·` or `▏` either, in any mode.
#[test]
fn every_mode_is_ascii_on_an_ascii_terminal() {
    let ascii = Caps {
        depth: ColorDepth::Ansi16,
        ansi: true,
        unicode: false,
    };
    for mode in [
        "browse",
        "pick",
        "sync pick",
        "form",
        "form end",
        "confirm",
        "renumbered",
    ] {
        let mut a = in_mode(mode);
        if mode == "browse" {
            a.warn(config::store_home_message(
                config::find("default_project").unwrap(),
            ));
        }
        for (w, h) in [(40, 12), (56, 16), (80, 24)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| render(&a, &theme::load("slate", None), &ascii, f))
                .unwrap();
            let text = all_text(term.backend().buffer());
            assert!(text.is_ascii(), "{mode} {w}x{h}:\n{text}");
        }
    }
}
