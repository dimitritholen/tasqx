//! The terminal while `watch` draws on it: one owner for every byte that goes
//! out and for giving the screen back (D321).
//!
//! `watch` can end on any of four threads: the paint loop's own return, the
//! interrupt handler, a panic on the feed's thread, and a write that fails half
//! way through a frame. Each used to have its own way out, and some had none.
//! Here they all take the one lock, so the screen is given back once, by
//! whoever is first, and nothing is drawn on it afterwards.

use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

/// The alternate screen, without its cursor.
const ENTER: &str = "\x1b[?1049h\x1b[?25l";

/// Undoes [`ENTER`] and everything a frame sets, wherever in the frame it
/// stopped: colour, automatic wrap, synchronized output, the cursor and the
/// buffer. An escape cuts off a sequence that was only half written.
const LEAVE: &str = "\x1b[0m\x1b[?7h\x1b[?2026l\x1b[?25h\x1b[?1049l";

enum State {
    /// Nothing has been written yet: there is nothing to undo.
    Untouched,
    /// The first byte of [`ENTER`] may be out.
    Drawing,
    /// Given back. Nothing more is written.
    Left,
}

struct Held<W: Write> {
    out: W,
    state: State,
}

impl<W: Write> Held<W> {
    fn put(&mut self, text: &str) -> io::Result<()> {
        self.out.write_all(text.as_bytes())?;
        self.out.flush()
    }

    fn leave(&mut self) {
        if let State::Drawing = std::mem::replace(&mut self.state, State::Left) {
            // Best effort: the writer may be the thing that failed.
            let _ = self.put(LEAVE);
        }
    }
}

/// A handle on the terminal; its clones share it.
pub(crate) struct Terminal<W: Write>(Arc<Mutex<Held<W>>>);

impl<W: Write> Clone for Terminal<W> {
    fn clone(&self) -> Self {
        Terminal(Arc::clone(&self.0))
    }
}

impl<W: Write> Terminal<W> {
    pub(crate) fn new(out: W) -> Self {
        Terminal(Arc::new(Mutex::new(Held {
            out,
            state: State::Untouched,
        })))
    }

    fn held(&self) -> MutexGuard<'_, Held<W>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the alternate screen. The way back is armed before the first byte
    /// goes out, so an error part way through still undoes what was written.
    pub(crate) fn enter(&self) -> io::Result<()> {
        let mut held = self.held();
        if let State::Left = held.state {
            return Err(given_back());
        }
        held.state = State::Drawing;
        held.put(ENTER).inspect_err(|_| held.leave())
    }

    /// Write one frame. `Ok(false)` when the reader is gone; that, and any
    /// other error, gives the screen back first.
    pub(crate) fn draw(&self, frame: &str) -> io::Result<bool> {
        let mut held = self.held();
        let State::Drawing = held.state else {
            return Err(given_back());
        };
        match held.put(frame) {
            Ok(()) => Ok(true),
            Err(e) => {
                held.leave();
                match e.kind() {
                    io::ErrorKind::BrokenPipe => Ok(false),
                    _ => Err(e),
                }
            }
        }
    }

    /// Give the screen back, then run `end` while still holding the terminal:
    /// an interrupt ends the process there, and a paint loop that is mid-look
    /// waits instead of reporting a screen it no longer has.
    pub(crate) fn leave_and<T>(&self, end: impl FnOnce() -> T) -> T {
        let mut held = self.held();
        held.leave();
        end()
    }

    /// Give the screen back from a panic hook, which runs before anything
    /// unwinds: so the message lands on the normal screen. A thread that
    /// panicked inside a write holds the lock itself, and waiting for that one
    /// would hang; its own [`Leave`] is dropped a moment later.
    pub(crate) fn leave_in_panic(&self) {
        for _ in 0..50 {
            match self.0.try_lock() {
                Ok(mut held) => return held.leave(),
                Err(TryLockError::Poisoned(held)) => return held.into_inner().leave(),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

/// Gives the screen back when it goes out of scope: every return, every `?`
/// and every unwind of the thread that draws.
pub(crate) struct Leave<W: Write>(pub Terminal<W>);

impl<W: Write> Drop for Leave<W> {
    fn drop(&mut self) {
        self.0.leave_and(|| ());
    }
}

fn given_back() -> io::Error {
    io::Error::other("the screen was already given back")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A terminal's end of the pipe: it takes `room` bytes, fails once with
    /// `kind`, and takes everything after that.
    struct Failing {
        got: Arc<Mutex<Vec<u8>>>,
        room: usize,
        kind: Option<io::ErrorKind>,
    }

    impl Write for Failing {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let n = match self.kind {
                Some(kind) if self.room == 0 => {
                    self.kind = None;
                    return Err(kind.into());
                }
                Some(_) => buf.len().min(self.room),
                None => buf.len(),
            };
            self.room -= n.min(self.room);
            self.got.lock().unwrap().extend_from_slice(&buf[..n]);
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn failing(room: usize, kind: io::ErrorKind) -> (Terminal<Failing>, impl Fn() -> String) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let term = Terminal::new(Failing {
            got: Arc::clone(&got),
            room,
            kind: Some(kind),
        });
        (term, move || {
            String::from_utf8_lossy(&got.lock().unwrap()).into_owned()
        })
    }

    const FRAME: &str = "\x1b[?2026h\x1b[?7l\x1b[H\x1b[0;31mferry\x1b[0m\x1b[?7h\x1b[?2026l";

    /// The review's blocker: a write that fails inside a frame used to end the
    /// process on the spot, with the alternate screen open, the cursor hidden,
    /// wrap off, synchronized output on and the last colour set. Cut at every
    /// byte of the entry and the frame, the last thing out is the whole way
    /// back, once.
    #[test]
    fn a_write_that_fails_anywhere_still_gives_the_terminal_back() {
        for kind in [io::ErrorKind::BrokenPipe, io::ErrorKind::Other] {
            for room in 0..ENTER.len() + FRAME.len() {
                let (term, got) = failing(room, kind);
                let end = {
                    let _leave = Leave(term.clone());
                    term.enter().and_then(|()| term.draw(FRAME))
                };
                let got = got();
                assert!(got.ends_with(LEAVE), "{kind:?} after {room}: {got:?}");
                assert_eq!(got.matches(LEAVE).count(), 1, "{got:?}");
                match (kind, room < ENTER.len()) {
                    (io::ErrorKind::BrokenPipe, false) => assert!(!end.unwrap()),
                    _ => assert_eq!(end.unwrap_err().kind(), kind),
                }
            }
        }
        for undone in ["0m", "?7h", "?2026l", "?25h", "?1049l"] {
            assert!(LEAVE.contains(&format!("\x1b[{undone}")), "{undone}");
        }
    }

    /// Nothing was changed, so nothing is undone: a refused filter and an
    /// interrupt during the first read leave the normal screen as it was. The
    /// screen cannot be opened after that either.
    #[test]
    fn a_terminal_that_was_never_opened_is_left_alone() {
        let (term, got) = failing(1000, io::ErrorKind::Other);
        drop(Leave(term.clone()));
        assert!(term.enter().is_err());
        assert_eq!(got(), "");
    }

    /// A panic on another thread gives the screen back from there, and the
    /// paint loop then writes nothing more and hears why.
    #[test]
    fn nothing_is_drawn_once_the_screen_is_given_back() {
        let (term, got) = failing(1000, io::ErrorKind::Other);
        let _leave = Leave(term.clone());
        term.enter().unwrap();
        let feed = term.clone();
        std::thread::spawn(move || feed.leave_in_panic())
            .join()
            .unwrap();
        assert!(term.draw(FRAME).is_err());
        drop(_leave);
        assert_eq!(got(), format!("{ENTER}{LEAVE}"));
    }

    /// The hook runs on the thread that panicked before its locks are let go,
    /// so it must not wait for a lock that thread holds.
    #[test]
    fn a_panic_inside_a_write_does_not_hang_the_hook() {
        let (term, got) = failing(1000, io::ErrorKind::Other);
        term.enter().unwrap();
        let held = term.held();
        term.leave_in_panic();
        drop(held);
        drop(Leave(term));
        assert_eq!(got(), format!("{ENTER}{LEAVE}"));
    }
}
