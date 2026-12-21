//! The one way to stdout, and what follows it: the notes on stderr and the exit
//! code a command hands on.

use std::io::Write;
use std::process::exit;

thread_local! {
    /// Lines a verb wants on stderr AFTER its stdout rendering: see
    /// [`note_after_output`].
    static NOTES_AFTER: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Queue a note for stderr, printed once the command's stdout rendering has
/// been written (D126). A write's echo is a card, and the card is the first
/// thing under the prompt; a note printed while the verb runs would land above
/// it on a terminal, because stderr is written at once and stdout only at the
/// end of `run`. Dropped under `--json`, where the result carries the same
/// text in full.
pub(crate) fn note_after_output(note: String) {
    NOTES_AFTER.with(|n| n.borrow_mut().push(note));
}

pub(crate) fn take_notes() -> Vec<String> {
    NOTES_AFTER.with(|n| std::mem::take(&mut *n.borrow_mut()))
}

thread_local! {
    /// The exit code a successful command hands on: see [`exit_after_output`].
    pub(crate) static EXIT_AFTER: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// Leave with `code` once the result has been written: `tasqx work` (D245)
/// succeeds as a command whatever its agent did, and the agent's exit code
/// is still the one the shell sees.
pub(crate) fn exit_after_output(code: i32) {
    EXIT_AFTER.with(|c| c.set(code));
}

/// Write a finished rendering to stdout, tolerating a reader that stops early.
///
/// NOT `print!`: that panics if stdout closes mid-write, and several of the
/// things that pass through here are large enough for the downstream reader to
/// close the pipe first — `tasqx docs --stdout | head` is ~87KB, and
/// `tasqx --json export | head` is unbounded. Closing a pipe early is a normal
/// shell idiom, not a crash, so BrokenPipe is success and every other write
/// error is the real error it is.
///
/// This lived inside `docs --stdout` alone, which is why it protected exactly
/// one of the commands that needed it. Then it lived on the `Exit::Out`
/// terminal alone, which is why `tasqx watch | head`, `manual`, and `api` —
/// the self-framed owners of stdout — still panicked: every stdout write
/// routes through here or [`emit_open`], not through `print!`.
pub(crate) fn emit(text: &str) {
    let _ = emit_open(text);
}

/// Like [`emit`], but reports whether the reader is still attached: `false`
/// means the pipe closed. A one-shot caller can ignore it (that is [`emit`]);
/// a streaming loop (`watch`) must not, or it keeps writing into a dead pipe
/// until killed instead of ending with the reader.
pub(crate) fn emit_open(text: &str) -> bool {
    match emit_via(&mut std::io::stdout(), text) {
        Ok(open) => open,
        Err(e) => {
            eprintln!("error: cannot write to stdout: {e}");
            exit(1);
        }
    }
}

/// The tolerant write itself, over any writer so the classification is
/// testable without a real process's stdout: `Ok(true)` written, `Ok(false)`
/// reader closed the pipe, `Err` a real write error.
fn emit_via(out: &mut impl Write, text: &str) -> std::io::Result<bool> {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
