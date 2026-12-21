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
