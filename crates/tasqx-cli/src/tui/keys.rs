//! The keys of a screen that asks before it removes something: `config edit`'s
//! disconnect (D323) and the notes browser's `x` (D322). A question is answered
//! by a key pressed at it, so a held key's repeats are told from a press
//! ([`Keys::next`]), and what was typed before it was drawn goes
//! ([`Keys::drop_typed`]).

use std::collections::HashSet;
use std::io;
use std::time::Duration;

use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::tui::list::KeyGate;
use crate::tui::Input;

/// How long the input must be silent before what came earlier counts as over.
/// Not zero: the Windows console answers a zero wait with "nothing" while a
/// record that is no event (a bare Shift) stands before the next key.
const QUIET: Duration = Duration::from_millis(20);

/// The key that says yes to a question.
const YES: KeyCode = KeyCode::Char('y');

/// What a question says to a `y` that is still down.
pub(crate) const STILL_HELD: &str = "let go of y for a moment, then press it";

/// The screen's events, each with whether it only repeats a key that is still
/// down. Everything the terminal sends is read through here, or a release would
/// be missed.
pub(crate) struct Keys<'a> {
    pub(crate) input: &'a mut dyn Input,
    /// The keys that are down. The Windows console reports a held key as one
    /// press after another and its release once, so a press of a key that
    /// never came up is the same press, repeated.
    down: HashSet<KeyCode>,
    /// Whether this terminal reports releases. Without them `down` says nothing.
    releases: bool,
    /// The `y` that removes, where no release is reported or one is made up
    /// behind every press: there a pause has to tell them apart (D320).
    yes: KeyGate,
    /// How long was waited since the last key.
    waited: Duration,
}

impl<'a> Keys<'a> {
    pub(crate) fn new(input: &'a mut dyn Input) -> Self {
        Keys {
            releases: input.windows_console(),
            input,
            down: HashSet::new(),
            yes: KeyGate::new(YES),
            waited: Duration::ZERO,
        }
    }

    pub(crate) fn next(&mut self, timeout: Option<Duration>) -> io::Result<Option<(Event, bool)>> {
        let asked = self.input.now();
        let event = self.input.next(timeout)?;
        self.waited += self.input.now().saturating_duration_since(asked);
        Ok(event.map(|event| {
            let again = matches!(&event, Event::Key(key) if self.repeats(key));
            (event, again)
        }))
    }

    /// Take note of `key`; whether it only repeats a press seen before.
    fn repeats(&mut self, key: &KeyEvent) -> bool {
        // Shift can change while a letter is down; it is the same key.
        let code = match key.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            code => code,
        };
        let waited = std::mem::take(&mut self.waited);
        self.yes.hear(&KeyEvent { code, ..*key }, waited);
        let held = match key.kind {
            KeyEventKind::Release => {
                self.releases = true;
                self.down.remove(&code);
                false
            }
            KeyEventKind::Repeat => true,
            KeyEventKind::Press => !self.down.insert(code) && self.releases,
        };
        held || (code == YES && self.yes.repeated())
    }

    /// Drop everything typed before now: keys pressed at a screen that has
    /// since changed are no answer to what it says. Whether a Ctrl-C was among
    /// them, which leaves whatever it was pressed at.
    pub(crate) fn drop_typed(&mut self) -> io::Result<bool> {
        let mut leave = false;
        while let Some((event, _)) = self.next(Some(QUIET))? {
            if let Event::Key(key) = event {
                leave |= interrupts(&key);
            }
        }
        Ok(leave)
    }
}

/// Whether `key` is Ctrl-C, which leaves from every mode. Not with Alt:
/// ctrl+alt is AltGr on Windows, and with it `c` is a character like any other.
pub(crate) fn interrupts(key: &KeyEvent) -> bool {
    key.kind == KeyEventKind::Press
        && key.code == KeyCode::Char('c')
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::ALT)
}
