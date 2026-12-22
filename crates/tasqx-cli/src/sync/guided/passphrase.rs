//! The questions about the passphrase: the one a copy has, or one for a new copy.

use tasqx_core::ApiError;

use super::{Before, Dialogue};
use crate::sync::layout::{self, row};
use crate::sync::prompt::Key;
use crate::sync::word_passphrase::propose;

impl Dialogue<'_> {
    /// Whether the remote holds a copy, which has a passphrase already.
    pub(in crate::sync) fn holds_a_copy(&mut self, before: Before) -> Result<bool, ApiError> {
        match before {
            Before::Nothing => Ok(false),
            Before::Copy => Ok(true),
            Before::Unknown => self.is_there_a_copy(),
        }
    }

    fn is_there_a_copy(&mut self) -> Result<bool, ApiError> {
        self.heading("Is there already a tasqx copy, from this or another computer?");
        self.rows(&[
            ("y".into(), "Yes", "type its passphrase".into()),
            ("n".into(), "No", "make a new passphrase".into()),
            row("esc", "Cancel"),
        ]);
        Ok(self.person.key(&[Key::Char('y'), Key::Char('n')])? == Key::Char('y'))
    }

    /// The passphrase of a copy that is there, twice as
    /// [`AskTwice`](crate::sync::answers::AskTwice) wants it.
    pub(in crate::sync) fn passphrase_of_the_copy(&mut self) -> Result<(String, String), ApiError> {
        self.heading("Type the passphrase of the copy that is there");
        self.prose(
            "Setup changes nothing in that copy. With another passphrase tasqx cannot \
             read it, and `tasqx sync` then stops and changes nothing.",
        );
        self.person.passphrase_twice()
    }

    /// The passphrase of a new copy, twice: the one proposed, or their own. The
    /// words are on a page of their own, which the terminal does not keep.
    pub(in crate::sync) fn new_passphrase(&mut self) -> Result<(String, String), ApiError> {
        let proposed = propose()?;
        let page = self.proposal(&proposed);
        let offered = [Key::Enter, Key::Char('o')];
        match self.person.key_on_a_page(&page, &offered)? {
            Some(Key::Enter) => Ok((proposed.clone(), proposed)),
            Some(Key::Char(_)) => self.own_passphrase(),
            None => {
                self.prose(
                    "This terminal keeps all that it shows, so tasqx proposes no passphrase \
                     here.",
                );
                self.own_passphrase()
            }
        }
    }

    fn own_passphrase(&mut self) -> Result<(String, String), ApiError> {
        self.heading("Your sync passphrase");
        self.prose(
            "Type one of several words, and keep it somewhere else than on this computer. \
             Without it nobody can read the copy.",
        );
        self.person.passphrase_twice()
    }

    fn proposal(&self, words: &str) -> String {
        let ctx = self.ctx;
        layout::heading(ctx, "Your sync passphrase")
            + &layout::strong(ctx, words)
            + &layout::prose(
                ctx,
                "Write these six words down now, with a space between each, and keep them \
                 somewhere else than on this computer. The copy is encrypted with them: \
                 without them nobody can read it, and your other computers need them too. \
                 tasqx shows them only here, and only now.",
            )
            + &layout::rows(
                ctx,
                &[
                    row("enter", "Use this passphrase"),
                    row("o", "Type my own"),
                    row("esc", "Cancel"),
                ],
            )
    }

    /// What is left to do once a new copy is set up.
    pub(in crate::sync) fn is_set_up(&mut self) {
        self.heading("A new sync passphrase is set");
        self.prose(
            "tasqx does not show it again. Run `tasqx sync` on this computer now. Set up your \
             other computers once that copy has arrived there, and type this same passphrase.",
        );
    }

    /// Another computer was first, so its passphrase is the one.
    pub(in crate::sync) fn a_copy_came_in(&mut self) {
        self.heading("The copy of another computer has just arrived");
        self.prose("It has a passphrase already, so the new one is not used.");
    }
}
