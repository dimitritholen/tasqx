//! A page the terminal does not keep (D352). The normal screen has a history
//! that a person can scroll back to, and that outlives the command, so a secret
//! is shown on the alternate screen, which has none.

use std::io::{self, Stderr, Write};

use ratatui::crossterm::event::Event;
use ratatui::crossterm::terminal::disable_raw_mode;

use super::prompt::cancelled;
use crate::serve::{Leave, Terminal};
use crate::theme::Caps;

/// Terminals with an alternate screen, by `TERM` up to its first `-`. GNU
/// screen has one only when its owner turns that on, and the Linux console and
/// the old hardware names have none.
const HAVE_A_PAGE: [&str; 12] = [
    "alacritty",
    "foot",
    "ghostty",
    "gnome",
    "kitty",
    "konsole",
    "mintty",
    "st",
    "tmux",
    "vte",
    "wezterm",
    "xterm",
];

/// Whether this terminal is known to have an alternate screen. One without it
/// skips the way in and keeps all that is shown.
pub(super) fn has_a_page(term: Option<&str>, windows: bool, caps: Caps) -> bool {
    // On a Windows console that takes no escapes, `caps` has no Unicode either.
    let takes_escapes = caps.ansi && caps.unicode;
    takes_escapes
        && match term.unwrap_or_default() {
            // Windows' own console: no shell there sets it.
            "" => windows,
            term => {
                let name = term.split('-').next().unwrap_or(term);
                HAVE_A_PAGE.contains(&name) || term.starts_with("rxvt-unicode")
            }
        }
}

/// Columns and rows.
pub(super) type Size = (u16, u16);

/// What the page shows in a window of one size.
pub(super) struct View {
    pub(super) text: String,
    /// All of it can be read there. If not, `text` says so instead.
    pub(super) whole: bool,
}

/// The page, for as long as this lives. Dropping it gives back the normal
/// screen as it was: on a return, an error and an unwinding panic. A panic's
/// message comes after that, and so does the end of the process on a signal.
pub(super) struct SecretScreen<'a, W: Write> {
    term: Terminal<W>,
    page: &'a dyn Fn(Size) -> View,
    size: Size,
    whole: bool,
    _leave: Leave<W>,
}

impl<'a> SecretScreen<'a, Stderr> {
    pub(super) fn open(page: &'a dyn Fn(Size) -> View, size: Size) -> io::Result<Self> {
        let mut screen = SecretScreen::on(io::stderr(), page);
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
        screen.draw(size)?;
        Ok(screen)
    }
}

impl<'a, W: Write> SecretScreen<'a, W> {
    fn on(out: W, page: &'a dyn Fn(Size) -> View) -> Self {
        let term = Terminal::new(out);
        SecretScreen {
            _leave: Leave(term.clone()),
            term,
            page,
            size: (0, 0),
            whole: false,
        }
    }

    /// Whether the whole page was in view when `event` came, in a window that
    /// has the size `now`. Lays the page out again for another size.
    pub(super) fn was_whole(&mut self, event: &Event, now: Size) -> io::Result<bool> {
        let was = self.whole && now == self.size;
        if now != self.size || matches!(event, Event::Resize(..)) {
            self.draw(now)?;
        }
        Ok(was)
    }

    /// Draw the page in one write.
    fn draw(&mut self, size: Size) -> io::Result<()> {
        let view = (self.page)(size);
        (self.size, self.whole) = (size, view.whole);
        // Raw mode takes a line break as down, not as down and back.
        let text = view.text.trim_end().replace('\n', "\r\n");
        self.term.draw(&format!("\x1b[H\x1b[2J{text}")).map(|_| ())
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

    fn page(size: Size) -> View {
        let whole = size.1 >= 5;
        let text = if whole {
            "Title\n\n  six words\n"
        } else {
            "larger"
        };
        View {
            text: text.into(),
            whole,
        }
    }

    /// All that names the secret is between the way in and the way out, on a
    /// return and on a panic.
    #[test]
    fn the_page_is_on_the_alternate_screen_only_and_goes_on_every_way_out() {
        for panics in [false, true] {
            let out = Out::default();
            let mut screen = SecretScreen::on(out.clone(), &page);
            let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                screen.term.enter().unwrap();
                screen.draw((80, 24)).unwrap();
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

    /// What is pressed counts for what was in view at that moment.
    #[test]
    fn a_page_is_whole_only_in_the_window_it_was_drawn_for() {
        let key = Event::FocusGained;
        let out = Out::default();
        let mut screen = SecretScreen::on(out.clone(), &page);
        screen.term.enter().unwrap();
        screen.draw((80, 24)).unwrap();
        assert!(screen.was_whole(&key, (80, 24)).unwrap());
        let drawn = |out: &Out| out.text().matches("\x1b[2J").count();
        assert_eq!(drawn(&out), 1);
        // Smaller, before the word of it has come.
        assert!(!screen.was_whole(&key, (80, 2)).unwrap());
        assert!(!screen.was_whole(&key, (80, 2)).unwrap());
        assert!(out.text().ends_with("larger"));
        // Larger again: what was pressed before it was drawn does not count.
        assert!(!screen.was_whole(&key, (80, 24)).unwrap());
        assert!(screen.was_whole(&key, (80, 24)).unwrap());
        assert_eq!(drawn(&out), 3);
        screen.was_whole(&Event::Resize(80, 24), (80, 24)).unwrap();
        assert_eq!(drawn(&out), 4, "a resize there and back garbles the page");
    }

    #[test]
    fn only_a_terminal_known_to_have_an_alternate_screen_gets_the_page() {
        let color = Caps {
            unicode: true,
            ansi: true,
            ..Caps::PLAIN
        };
        for term in ["xterm", "xterm-256color", "tmux-256color", "xterm-kitty"] {
            assert!(has_a_page(Some(term), false, color), "{term}");
            assert!(has_a_page(Some(term), true, color), "{term}");
            assert!(!has_a_page(Some(term), true, Caps::PLAIN), "{term}");
        }
        for term in ["linux", "vt100", "vt220", "ansi", "cygwin", "screen", "new"] {
            assert!(!has_a_page(Some(term), false, color), "{term}");
            assert!(!has_a_page(Some(term), true, color), "{term}");
        }
        assert!(!has_a_page(Some("screen.xterm-256color"), false, color));
        assert!(has_a_page(None, true, color), "Windows' own console");
        assert!(!has_a_page(None, false, color));
        let legacy = Caps {
            unicode: false,
            ..color
        };
        assert!(!has_a_page(None, true, legacy));
    }
}
