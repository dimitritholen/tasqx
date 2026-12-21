//! Opening the alt screen: who may, what a screen draws on and reads from, and
//! the way in and out.

use std::io;
use std::sync::atomic::Ordering;

use super::basic_sgr::BasicSgr;
use super::restore::{install_panic_hook, install_signal_teardown, Restore, IN_RAW_MODE};
use crate::theme::{Caps, ColorDepth};

/// Whether a full-screen alt-screen UI may run at this capability level.
///
/// `Caps::PLAIN` is exactly the set of situations where writing escape codes is
/// wrong: stdout piped or redirected, `TERM=dumb`, and a pre-VT Windows console
/// under `NO_COLOR`. On any of those an alt-screen UI would either dump
/// `\x1b[?1049h` into a file or paint a screen the terminal cannot clear.
///
/// Interactivity is asked of the STREAMS, not of the colour detector.
///
/// This was first written as `*caps != Caps::PLAIN`, reusing `Caps::detect` on
/// the reasoning that one detector beats two. That was wrong, and the bug it
/// caused was worse than escape codes in a pipe: `CLICOLOR_FORCE=1 tasqx config
/// edit | cat` HUNG FOREVER and had to be killed. `Caps` answers "may I emit
/// colour", and `CLICOLOR_FORCE` exists precisely to say "colour even when
/// piped" — the opposite of "a human is at the keyboard". Conflating them let
/// the event loop start against a stdin that never delivers a key.
///
/// Both streams are checked: stdout because the alternate screen is written
/// there, stdin because the loop blocks reading keys from it. Either one being
/// redirected means nobody is driving this.
pub fn is_interactive(caps: &Caps) -> bool {
    use std::io::IsTerminal;
    is_interactive_with(
        caps,
        std::io::stdout().is_terminal(),
        std::io::stdin().is_terminal(),
    )
}

/// The rule itself, with the stream facts injected.
///
/// Split out because the real `is_interactive` can only ever answer `false`
/// under a test harness — cargo pipes stdout — so the policy would otherwise be
/// untestable at exactly the point it just went wrong. Same move `config/file.rs`
/// makes by taking an explicit directory and `datetime.rs` by taking an
/// explicit `now`.
///
/// The `*caps != Caps::PLAIN` term survives the `CLICOLOR_FORCE` lesson because
/// it is not a second answer to "is a human there": `TERM=dumb` and a pre-VT
/// Windows console under `NO_COLOR` are both real ttys that cannot be painted
/// on, and only `Caps::detect` — which runs the Windows VT probe a bare
/// `is_terminal()` knows nothing about — can tell. It narrows the two stream
/// facts; it never stands in for them.
pub fn is_interactive_with(caps: &Caps, stdout_tty: bool, stdin_tty: bool) -> bool {
    stdout_tty && stdin_tty && *caps != Caps::PLAIN
}

/// A terminal a screen's loop draws on. Every loop is written against this
/// rather than the real `CrosstermBackend<Stdout>`, so the dashboard can run
/// `pick` and the notes browser on its own terminal (D58: one `with_terminal`
/// per session) and a test can run the same loops on a recording backend.
pub(crate) trait Term: ratatui::backend::Backend<Error = io::Error> {}

impl<B: ratatui::backend::Backend<Error = io::Error>> Term for B {}

/// Where a screen's events come from, and the clock they are measured on.
///
/// `Crossterm` is the terminal; a test hands in a script. The clock belongs
/// here too because the dashboard's auto-refresh is decided by time since the
/// last read (#33), and a script that says "a key every second" has to say
/// what a second is.
pub(crate) trait Input {
    /// The next event, waiting at most `timeout` (forever on `None`); `None`
    /// back when the wait ran out first.
    fn next(
        &mut self,
        timeout: Option<std::time::Duration>,
    ) -> io::Result<Option<ratatui::crossterm::event::Event>>;

    /// The instant now, on this input's clock.
    fn now(&self) -> std::time::Instant;

    /// Whether this is the Windows console: pasted text arrives as key presses,
    /// one after another with no time between them, rather than as one
    /// `Event::Paste`, and every key that is let go is reported.
    fn windows_console(&self) -> bool {
        false
    }
}

/// The real terminal's events, on the real clock.
pub(crate) struct Crossterm;

impl Input for Crossterm {
    fn next(
        &mut self,
        timeout: Option<std::time::Duration>,
    ) -> io::Result<Option<ratatui::crossterm::event::Event>> {
        use ratatui::crossterm::event;
        match timeout {
            Some(t) if !event::poll(t)? => Ok(None),
            _ => event::read().map(Some),
        }
    }

    fn now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }

    fn windows_console(&self) -> bool {
        cfg!(windows)
    }
}

/// Enter the alt screen, run `body` against a real terminal, and restore on
/// every exit path.
///
/// This is the untestable part of the module, and it is kept to exactly this: no
/// decisions, no state, no rendering. Everything it calls — the gate, the state
/// machine, the renderer, the restore sequence — is tested elsewhere.
pub fn with_terminal<T>(
    body: impl FnOnce(
        &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<BasicSgr<io::Stdout>>>,
    ) -> io::Result<T>,
) -> io::Result<T> {
    use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen};

    install_panic_hook();
    install_signal_teardown();
    enable_raw_mode()?;
    // Arming happens only once the alt screen is actually entered, so a failure
    // here cannot leave a guard that emits a leave-alt-screen for a screen we
    // never entered — that sequence on a normal screen eats scrollback.
    if let Err(e) = ratatui::crossterm::execute!(
        io::stdout(),
        EnterAlternateScreen,
        ratatui::crossterm::cursor::Hide
    ) {
        let _ = disable_raw_mode();
        return Err(e);
    }
    IN_RAW_MODE.store(true, Ordering::SeqCst);
    // From here every exit — `?`, an early return inside `body`, or a panic
    // unwinding through this frame — runs the guard's Drop.
    let guard = Restore::new(io::stdout(), true);
    // The rewrite is for a 16-colour terminal only: at every other depth the
    // bytes go straight through. `Caps::detect` is what every screen's
    // context was built from.
    let out_stream = if crate::theme::Caps::detect().depth == ColorDepth::Ansi16 {
        BasicSgr::new(io::stdout())
    } else {
        BasicSgr::off(io::stdout())
    };
    let backend = ratatui::backend::CrosstermBackend::new(out_stream);
    let out = ratatui::Terminal::new(backend).and_then(|mut t| body(&mut t));
    drop(guard);
    out
}

#[cfg(test)]
mod tests;
