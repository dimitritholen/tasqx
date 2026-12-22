//! Asking on the terminal: a connector's field, a key, a line, and a secret,
//! which does not echo.

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal;
use tasqx_core::remote::Field;
use tasqx_core::ApiError;

use super::secret_screen::{has_a_page, SecretScreen, Size, View};
use crate::theme::Caps;
use crate::tui::discard_typed_input;
use crate::tui::list::KeyGate;

/// A key that answers a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Enter,
    Char(char),
}

/// Who setup talks to: the terminal, or a test's script.
pub(super) trait Person {
    /// Show `text`, which ends in a line break.
    fn say(&mut self, text: &str);
    /// The first of `offered` that is pressed. Esc and Ctrl-C cancel setup.
    fn key(&mut self, offered: &[Key]) -> Result<Key, ApiError>;
    /// The first of `offered` that is pressed while `page` is shown where the
    /// terminal does not keep it. `None`, with nothing shown, when it has no
    /// such place. Enter counts only while the whole page is in view.
    fn key_on_a_page(
        &mut self,
        page: &dyn Fn(Size) -> View,
        offered: &[Key],
    ) -> Result<Option<Key>, ApiError>;
    /// Wait until `done`, which waits for a moment itself and then tells. Esc
    /// and Ctrl-C cancel setup.
    fn until(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError>;
    /// A line of text, which echoes.
    fn line(&mut self, label: &str) -> Result<String, ApiError>;
    /// The passphrase, typed twice, which does not echo.
    fn passphrase_twice(&mut self) -> Result<(String, String), ApiError>;
}

/// The person at this terminal. What is said goes to stderr.
pub(super) struct AtTerminal {
    /// An Enter that is held down answers one question, not the next as well.
    enter: KeyGate,
    heard: Instant,
}

impl AtTerminal {
    pub(super) fn new() -> AtTerminal {
        let mut enter = KeyGate::new(KeyCode::Enter);
        // The one that ran the command can still be down.
        enter.arm();
        AtTerminal {
            enter,
            heard: Instant::now(),
        }
    }

    /// The answer `key` gives, `None` when it gives none.
    fn answer(&mut self, key: &KeyEvent, offered: &[Key]) -> Result<Option<Key>, ApiError> {
        let waited = self.heard.elapsed();
        self.heard = Instant::now();
        self.enter.hear(key, waited);
        if key.kind == KeyEventKind::Release {
            return Ok(None);
        }
        if cancels(key) {
            return Err(cancelled());
        }
        let pressed = match key.code {
            KeyCode::Enter if !self.enter.repeated() => Key::Enter,
            KeyCode::Char(c) => Key::Char(c.to_ascii_lowercase()),
            _ => return Ok(None),
        };
        Ok(offered.contains(&pressed).then_some(pressed))
    }
}

impl Person for AtTerminal {
    fn say(&mut self, text: &str) {
        eprint!("{text}");
    }

    fn key(&mut self, offered: &[Key]) -> Result<Key, ApiError> {
        // What was typed before the question was shown is no answer to it.
        discard_typed_input();
        let _raw = Raw::enter()?;
        loop {
            if let Event::Key(key) = event::read().map_err(failed)? {
                if let Some(answer) = self.answer(&key, offered)? {
                    return Ok(answer);
                }
            }
        }
    }

    fn key_on_a_page(
        &mut self,
        page: &dyn Fn(Size) -> View,
        offered: &[Key],
    ) -> Result<Option<Key>, ApiError> {
        let term = std::env::var("TERM").ok();
        if !has_a_page(term.as_deref(), cfg!(windows), Caps::detect_stderr()) {
            return Ok(None);
        }
        discard_typed_input();
        // Dropped in the other order: the normal screen is back before the
        // terminal takes Ctrl-C as a signal again.
        let _raw = Raw::enter()?;
        let size = || terminal::size().map_err(failed);
        let mut screen = SecretScreen::open(page, size()?).map_err(failed)?;
        loop {
            let event = event::read().map_err(failed)?;
            let whole = screen.was_whole(&event, size()?).map_err(failed)?;
            if let Event::Key(key) = event {
                let answer = self.answer(&key, offered)?;
                if answer.is_some_and(|key| whole || key != Key::Enter) {
                    return Ok(answer);
                }
            }
        }
    }

    fn until(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError> {
        const LOOK: Duration = Duration::from_millis(50);
        let _raw = Raw::enter()?;
        while !done(LOOK) {
            while event::poll(Duration::ZERO).map_err(failed)? {
                if let Event::Key(key) = event::read().map_err(failed)? {
                    self.answer(&key, &[])?;
                }
            }
        }
        Ok(())
    }

    fn line(&mut self, label: &str) -> Result<String, ApiError> {
        line(label)
    }

    fn passphrase_twice(&mut self) -> Result<(String, String), ApiError> {
        let typed = passphrase_twice()?;
        self.say("\n");
        Ok(typed)
    }
}

fn failed(e: std::io::Error) -> ApiError {
    ApiError::internal(format!("cannot read from the terminal: {e}"))
}

pub(super) fn cancelled() -> ApiError {
    ApiError::bad_request("setup cancelled")
}

fn cancels(key: &KeyEvent) -> bool {
    key.code == KeyCode::Esc
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

fn show(prompt: &str) {
    let mut err = std::io::stderr();
    let _ = write!(err, "{prompt}: ");
    let _ = err.flush();
}

pub(super) fn ask(field: &Field) -> Result<String, ApiError> {
    eprintln!("{}", field.help);
    if let Some(url) = &field.help_url {
        eprintln!("  {url}");
    }
    if field.secret {
        show(&field.label);
        return secret();
    }
    line(&field.label)
}

fn line(label: &str) -> Result<String, ApiError> {
    show(label);
    let mut line = String::new();
    let read = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(failed)?;
    if read == 0 {
        // The end of the input: no later question gets an answer either.
        return Err(cancelled());
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

/// The sync passphrase, asked twice without echo.
pub(super) fn passphrase() -> Result<(String, String), ApiError> {
    eprintln!(
        "Every snapshot is encrypted with this passphrase before it leaves this machine. \
         Every machine syncing with this remote needs the same one; without it the \
         snapshots cannot be read."
    );
    passphrase_twice()
}

fn passphrase_twice() -> Result<(String, String), ApiError> {
    show("Sync passphrase");
    let first = secret()?;
    show("Again, to confirm");
    let again = secret()?;
    Ok((first, again))
}

/// Raw mode leaves the terminal on every way out of here.
struct Raw;

impl Raw {
    fn enter() -> Result<Raw, ApiError> {
        terminal::enable_raw_mode().map_err(failed)?;
        Ok(Raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

fn secret() -> Result<String, ApiError> {
    let typed = {
        let _raw = Raw::enter()?;
        read_secret()
    };
    eprintln!();
    typed
}

fn read_secret() -> Result<String, ApiError> {
    let mut value = String::new();
    loop {
        let Event::Key(key) = event::read().map_err(failed)? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if cancels(&key) {
            return Err(cancelled());
        }
        match key.code {
            KeyCode::Enter => return Ok(value),
            KeyCode::Backspace => {
                value.pop();
            }
            KeyCode::Char(c) => value.push(c),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn only_an_offered_key_answers_and_esc_cancels() {
        let mut person = AtTerminal::new();
        let offered = [Key::Char('1'), Key::Char('r')];
        let mut answer = |code| person.answer(&press(code), &offered);
        assert_eq!(answer(KeyCode::Char('x')).unwrap(), None);
        assert_eq!(answer(KeyCode::Enter).unwrap(), None);
        assert_eq!(answer(KeyCode::Char('R')).unwrap(), Some(Key::Char('r')));
        assert!(answer(KeyCode::Esc).is_err());
    }

    /// The Enter that ran the command, or answered the question before, is
    /// still down: it would accept a passphrase nobody has read.
    #[test]
    fn a_held_enter_accepts_nothing() {
        let mut person = AtTerminal::new();
        let held = person.answer(&press(KeyCode::Enter), &[Key::Enter]);
        assert_eq!(held.unwrap(), None);
        person.heard = Instant::now() - KeyGate::FIRST_REPEAT * 2;
        let pressed = person.answer(&press(KeyCode::Enter), &[Key::Enter]);
        assert_eq!(pressed.unwrap(), Some(Key::Enter));
    }
}
