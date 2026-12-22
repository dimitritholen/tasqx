//! Who setup talks to.

use std::time::Duration;

use tasqx_core::ApiError;

use super::asking::stdin_is_terminal;
use super::prompt::AtTerminal;
use super::secret_screen::{Size, View};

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
    /// The passphrase of a copy it is tried on, which does not echo.
    fn passphrase(&mut self) -> Result<String, ApiError>;
    /// The passphrase, typed twice, which does not echo.
    fn passphrase_twice(&mut self) -> Result<(String, String), ApiError>;
}

/// Whoever there is to talk to.
pub(super) fn at_hand() -> Box<dyn Person> {
    match stdin_is_terminal() {
        true => Box::new(AtTerminal::new()),
        false => Box::new(Nobody),
    }
}

/// There is no terminal: what is said goes to stderr, and nothing is asked.
pub(super) struct Nobody;

impl Nobody {
    fn asked<T>() -> Result<T, ApiError> {
        Err(ApiError::bad_request("this is not a terminal to ask on"))
    }
}

impl Person for Nobody {
    fn say(&mut self, text: &str) {
        eprint!("{text}");
    }

    fn key(&mut self, _: &[Key]) -> Result<Key, ApiError> {
        Nobody::asked()
    }

    fn key_on_a_page(
        &mut self,
        _: &dyn Fn(Size) -> View,
        _: &[Key],
    ) -> Result<Option<Key>, ApiError> {
        Nobody::asked()
    }

    fn until(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError> {
        while !done(Duration::from_millis(50)) {}
        Ok(())
    }

    fn line(&mut self, _: &str) -> Result<String, ApiError> {
        Nobody::asked()
    }

    fn passphrase(&mut self) -> Result<String, ApiError> {
        Nobody::asked()
    }

    fn passphrase_twice(&mut self) -> Result<(String, String), ApiError> {
        Nobody::asked()
    }
}
