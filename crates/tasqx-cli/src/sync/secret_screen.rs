//! A page the terminal does not keep (D352). The normal screen has a history
//! that a person can scroll back to, and that outlives the command, so a secret
//! is shown on the alternate screen, which has none.

use std::io::{self, Stderr, Write};

use ratatui::crossterm::terminal::{self, disable_raw_mode};

use super::prompt::cancelled;
use crate::serve::{Leave, Terminal};

/// The page, for as long as this lives. Dropping it gives back the normal
/// screen as it was: on a return, an error and an unwinding panic. A panic's
/// message comes after that, and so does the end of the process on a signal.
pub(super) struct SecretScreen<W: Write> {
    term: Terminal<W>,
    page: String,
    _leave: Leave<W>,
}

impl SecretScreen<Stderr> {
    pub(super) fn open(page: String) -> io::Result<Self> {
        let screen = SecretScreen::on(io::stderr(), page);
        let signal = screen.term.clone();
        // Ctrl-C is a key here, so this is for a signal from outside. One that
        // is set already has another screen to give back, and none is.
        let _ = ctrlc::set_handler(move || {
            signal.leave_and(|| {
                let _ = disable_raw_mode();
                std::process::exit(cancelled().exit_code())
            })
        });
        let (hook, before) = (screen.term.clone(), std::panic::take_hook());
        std::panic::set_hook(Box::new(move |info| {
            hook.leave_in_panic();
            let _ = disable_raw_mode();
            before(info);
        }));
        screen.term.enter()?;
        screen.draw()?;
        Ok(screen)
    }

    pub(super) fn draw(&self) -> io::Result<()> {
        let rows = terminal::size().map_or(usize::MAX, |(_, rows)| rows.into());
        self.draw_in(rows)
    }
}

impl<W: Write> SecretScreen<W> {
    fn on(out: W, page: String) -> Self {
        let term = Terminal::new(out);
        SecretScreen {
            _leave: Leave(term.clone()),
            term,
            page,
        }
    }

    /// Draw the page in one write. One that is higher than the screen would
    /// push its first lines out, so it loses its blank lines and then its end.
    fn draw_in(&self, rows: usize) -> io::Result<()> {
        let mut lines: Vec<&str> = self.page.trim_end().lines().collect();
        if lines.len() > rows {
            lines.retain(|line| !line.is_empty());
            lines.truncate(rows);
        }
        // Raw mode takes a line break as down, not as down and back.
        self.term
            .draw(&format!("\x1b[H\x1b[2J{}", lines.join("\r\n")))
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Out(Arc<Mutex<Vec<u8>>>);

    impl Write for Out {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Out {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    const PAGE: &str = "Title\n\n  six words\n\n  enter  Use\n\n";

    /// All that names the secret is between the way in and the way out, on a
    /// return and on a panic.
    #[test]
    fn the_page_is_on_the_alternate_screen_only_and_goes_on_every_way_out() {
        for panics in [false, true] {
            let out = Out::default();
            let screen = SecretScreen::on(out.clone(), PAGE.into());
            let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                screen.term.enter().unwrap();
                screen.draw_in(24).unwrap();
                assert!(!panics, "a panic while the page is shown");
            }));
            assert_eq!(end.is_err(), panics);
            let text = out.text();
            let (before, rest) = text.split_once("\x1b[?1049h").expect("the way in");
            let (page, after) = rest.split_once("\x1b[?1049l").expect("the way out");
            assert!(page.contains("six words"), "{page:?}");
            assert!(
                !before.contains("six") && !after.contains("six"),
                "{text:?}"
            );
            assert!(!after.contains("\x1b[?1049"), "left twice: {text:?}");
        }
    }

    #[test]
    fn a_low_screen_keeps_the_words_and_never_scrolls() {
        for (rows, breaks) in [(24, 4), (3, 2), (2, 1)] {
            let out = Out::default();
            let screen = SecretScreen::on(out.clone(), PAGE.into());
            screen.term.enter().unwrap();
            screen.draw_in(rows).unwrap();
            assert!(out.text().contains("six words"), "{rows}");
            assert_eq!(out.text().matches("\r\n").count(), breaks, "{rows}");
        }
    }
}
