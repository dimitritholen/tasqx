//! Giving the terminal back on every way out: a return, a panic, a signal.

use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};

/// The bytes that hand the terminal back: leave the alternate screen and show
/// the cursor again.
///
/// Written through an explicit writer rather than straight to stdout so the
/// restore path is assertable. It has to be — the failure it prevents (a shell
/// left with no echo and no cursor after a panic) cannot be discovered by
/// running the test suite, only by a user hitting it.
pub fn write_restore(w: &mut impl Write) -> io::Result<()> {
    // Written literally rather than through `execute!` so the test can name the
    // exact sequences. These are the standard xterm codes crossterm emits for
    // `LeaveAlternateScreen` and `cursor::Show`, after `DisableBracketedPaste`
    // for the screen that asked for it (`config edit`, D323); off is what a
    // terminal starts with, so it changes nothing after the others.
    w.write_all(b"\x1b[?2004l\x1b[?1049l\x1b[?25h")?;
    w.flush()
}

/// Set when the terminal is in raw mode and the alternate screen, so the panic
/// hook knows whether it has anything to undo. `watch` draws without raw mode
/// and keeps its own (`serve::watch::terminal`, D321).
/// Swapped to false by whoever restores first, so the guard and the hook
/// cannot both emit the sequence.
pub(super) static IN_RAW_MODE: AtomicBool = AtomicBool::new(false);

/// Restore the terminal if — and only if — this is the first claim on it.
///
/// This is the body of the panic hook, extracted so it can be tested without
/// installing a process-global hook (`set_hook` is shared state that cargo's
/// parallel test threads would race on). Returns whether it did the work.
///
/// The double-restore it prevents is real: the hook fires, then unwinding runs
/// the guard's `Drop`, and a second `\x1b[?1049l` on a terminal that is no
/// longer in the alt screen scrolls the user's scrollback away.
pub fn restore_once(flag: &AtomicBool, w: &mut impl Write) -> bool {
    if flag.swap(false, Ordering::SeqCst) {
        let _ = write_restore(w);
        true
    } else {
        false
    }
}

/// Restores the terminal when it goes out of scope — including while a panic
/// unwinds, and including on the error paths where an early `return` would
/// otherwise skip a hand-written cleanup call.
///
/// The guard alone is NOT enough, which is why [`install_panic_hook`] exists
/// too: Rust runs the panic hook (which prints the message) *before* unwinding
/// starts, so a guard-only design prints the panic into the alt screen and then
/// wipes it off the user's display. The hook restores first so the message
/// lands on the normal screen; the guard covers every non-panic exit.
pub struct Restore<W: Write> {
    out: W,
    /// Whether a real console needs `disable_raw_mode` as well. False in tests,
    /// which drive the guard with an in-memory writer and no console at all.
    raw: bool,
}

impl<W: Write> Restore<W> {
    pub fn new(out: W, raw: bool) -> Self {
        Restore { out, raw }
    }
}

impl<W: Write> Drop for Restore<W> {
    fn drop(&mut self) {
        // Copied out because the closure and `self.out` both borrow `self`.
        let raw = self.raw;
        restore_terminal(&IN_RAW_MODE, &mut self.out, || {
            if raw {
                let _ = ratatui::crossterm::terminal::disable_raw_mode();
            }
        });
    }
}

/// The whole restore: the escape sequences AND the console mode, behind the one
/// latch, so the two callers cannot each do half of it.
///
/// They used to. `Drop` read `restore_once(..) && self.raw` and the hook threw
/// the answer away, so whichever ran second had already lost the latch and
/// `disable_raw_mode` never fired at all — the hook always runs first, because
/// Rust prints the panic message before it unwinds. The escape codes hid it:
/// the alt screen was left and the cursor came back, so the terminal *looked*
/// restored while still swallowing every keystroke (DESIGN.md D26).
///
/// `disable_raw` is injected rather than called directly because a test process
/// has no console to take out of raw mode — the same seam `is_interactive_with`
/// uses for the stream facts, and the only way to prove the hook side performs
/// this step instead of silently dropping it again.
fn restore_terminal(flag: &AtomicBool, w: &mut impl Write, disable_raw: impl FnOnce()) -> bool {
    if restore_once(flag, w) {
        disable_raw();
        true
    } else {
        // Lost the latch: somebody else already handed the terminal back, and
        // this process may no longer own a console to reconfigure.
        false
    }
}

/// Chain a terminal restore in front of the existing panic hook.
///
/// Untestable by construction — `set_hook` is process-global — so the logic it
/// installs lives in [`panic_restore`], which is tested directly. The closure
/// here is the plumbing only.
pub(super) fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        panic_restore(&mut io::stdout(), || {
            let _ = ratatui::crossterm::terminal::disable_raw_mode();
        });
        prev(info);
    }));
}

/// The body of the panic hook, extracted so it can be driven with an in-memory
/// writer and a console step the test can count.
///
/// Unconditionally asking to leave raw mode is safe: `IN_RAW_MODE` is armed at
/// exactly one place, after both `enable_raw_mode` and `EnterAlternateScreen`
/// have succeeded, so winning the latch means raw mode really is on. A panic
/// raised outside `with_terminal` loses the latch and touches nothing.
fn panic_restore(w: &mut impl Write, disable_raw: impl FnOnce()) -> bool {
    restore_terminal(&IN_RAW_MODE, w, disable_raw)
}

/// Best-effort install of a background thread that restores the terminal
/// before the process dies of SIGTERM, SIGHUP or SIGQUIT — the paths a daily
/// tmux user actually hits from *outside* the app: `timeout 30 tasqx
/// dashboard` in a hotkey wrapper, `pkill tasqx` after an agent run, a
/// systemd/supervisor stop, `kill %1` from the shell. Installed once per
/// process the first time `with_terminal` runs, not once per call: nothing
/// stops a process from calling it more than once, and a fresh listener
/// thread per call would leak.
///
/// This closes the gap D26's "On terminal safety" note left open on purpose:
/// the panic hook and the `Restore` guard cover a panic and the three
/// key-driven exits (`q`, `esc`, `ctrl-c` — raw mode disables `ISIG`, so a
/// terminal-generated Ctrl-C reaches the app as an ordinary `KeyEvent`, never
/// as a signal). Neither one runs for a signal delivered from outside the
/// process: with no handler installed, the default disposition for these
/// three is to terminate immediately, before any Rust code — `Drop` included
/// — gets a chance to run.
///
/// Unix only. SIGTERM/SIGHUP/SIGQUIT are POSIX signals with no Windows
/// equivalent; the nearest analogues there (console close/logoff/shutdown,
/// via `SetConsoleCtrlHandler`) are a different mechanism this module does
/// not wire up.
#[cfg(unix)]
pub(super) fn install_signal_teardown() {
    use signal_hook::consts::{SIGHUP, SIGQUIT, SIGTERM};

    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        spawn_signal_listener(&[SIGTERM, SIGHUP, SIGQUIT], |sig| {
            restore_terminal(&IN_RAW_MODE, &mut io::stdout(), || {
                let _ = ratatui::crossterm::terminal::disable_raw_mode();
            });
            // Reset to the default disposition and re-raise, so the process
            // still dies of the exact signal it was sent — a shell or
            // supervisor reading the exit status (`$?`, `WIFSIGNALED`) sees
            // the same thing it would have without any handler installed.
            // `signal_hook`'s own `Signals::forever` docs use this identical
            // pattern to let SIGTSTP take effect after cleanup.
            let _ = signal_hook::low_level::emulate_default_handler(sig);
        });
    });
}

#[cfg(not(unix))]
pub(super) fn install_signal_teardown() {}

/// Spawn a background thread that blocks for the first of `sigs` to arrive,
/// then runs `on_signal` with the signal number that fired.
///
/// Split out of [`install_signal_teardown`] so the real `signal_hook` wiring —
/// register, block, dispatch — can be driven by a test with a signal that is
/// safe to raise against the test binary itself (`SIGUSR1`), instead of one
/// whose whole point is to end the process. `emulate_default_handler` really
/// does that, which is why it lives in the caller and not here — the same
/// reason `set_hook` stays out of the tested `panic_restore`.
///
/// Returns whether registration succeeded, so a caller that could not get a
/// listener at least knows it is back to the pre-fix behaviour rather than
/// silently believing it is covered.
#[cfg(unix)]
fn spawn_signal_listener(sigs: &[i32], on_signal: impl FnOnce(i32) + Send + 'static) -> bool {
    let mut signals = match signal_hook::iterator::Signals::new(sigs) {
        Ok(s) => s,
        Err(_) => return false,
    };
    std::thread::spawn(move || {
        if let Some(sig) = signals.forever().next() {
            on_signal(sig);
        }
    });
    true
}

#[cfg(test)]
mod tests;
