//! How wide the stream is, in cells.

use std::io::IsTerminal;

use crate::theme::ctx::Ctx;

/// The live width of the output surface, in cells.
///
/// Three sources, in falling order of authority: an explicit `COLUMNS` (the
/// de-facto override, and the only handle a user has when tasqx runs inside
/// something that lies about its size), the terminal itself, and — when the
/// stream is a pipe or the terminal will not answer — [`Ctx::DEFAULT_COLS`].
///
/// It is read ONCE, at context construction, rather than per table: a resize
/// mid-command would otherwise draw a header at one width and its rows at
/// another, and every row of one `list` must agree with every other.
pub fn detect_cols() -> usize {
    cols_of(std::io::stdout().is_terminal())
}

/// [`detect_cols`] for stderr, where a note goes: `tasqx export > slice.json`
/// has no stdout width, but the note about it lands on a terminal that has
/// one (D126).
pub fn detect_stderr_cols() -> usize {
    cols_of(std::io::stderr().is_terminal())
}

/// The width of a stream that is, or is not, a terminal.
fn cols_of(is_terminal: bool) -> usize {
    if let Some(n) = std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
    {
        return n;
    }
    // A redirected stream has no width — asking the *terminal* would answer
    // with the size of a window the bytes are not going to, so don't ask.
    if !is_terminal {
        return Ctx::DEFAULT_COLS;
    }
    ratatui::crossterm::terminal::size()
        .map(|(w, _)| w as usize)
        .unwrap_or(Ctx::DEFAULT_COLS)
}
