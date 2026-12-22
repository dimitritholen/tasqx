//! Which passphrase a setup gets, and that it opens the copy it is for.

use std::cell::RefCell;

use tasqx_core::ApiError;

use super::{Asking, Became, Look};
use crate::sync::answers::{collect_passphrase, PASSPHRASE_ENV};
use crate::sync::guided::{Before, Dialogue};
use crate::sync::trial::opens;

impl Asking<'_> {
    /// The passphrase, and what this computer becomes with it: from the
    /// environment, else asked for. `look` looks at the remote. A copy that is
    /// there has to open with it, before anything is saved (D354).
    ///
    /// It looks again once a new passphrase is agreed on, which is right before
    /// the answers are saved. Setup takes a while, and another computer's copy
    /// can have come in: a new passphrase could not open that one.
    pub(in crate::sync) fn passphrase(
        &self,
        dialogue: &mut Dialogue,
        look: &Look,
    ) -> Result<(String, Became), ApiError> {
        if (self.env)(PASSPHRASE_ENV).is_some() {
            let given = collect_passphrase(self.env, None)?;
            let became = self.given_for(&given, &look(dialogue)?)?;
            return Ok((given, became));
        }
        let mut before = look(dialogue)?;
        if !dialogue.holds_a_copy(&before)? {
            let new = self.ask(dialogue, |d| d.new_passphrase())?;
            before = look(dialogue)?;
            if !matches!(before, Before::Copy(_)) {
                return Ok((new, Became::New));
            }
            dialogue.a_copy_came_in();
        }
        let of_the_copy = match &before {
            Before::Copy(copy) => dialogue.passphrase_of(copy)?,
            _ => self.ask(dialogue, |d| d.passphrase_of_the_copy())?,
        };
        Ok((of_the_copy, Became::Joined))
    }

    /// What a passphrase from the environment makes of this computer.
    fn given_for(&self, given: &str, before: &Before) -> Result<Became, ApiError> {
        match before {
            Before::Copy(copy) if !opens(given, copy)? => Err(ApiError::bad_request(format!(
                "sync: the passphrase in {PASSPHRASE_ENV} is not the one of the copy that is \
                 there. Nothing was changed"
            ))),
            Before::Copy(_) => Ok(Became::Joined),
            _ => Ok(Became::Unsaid),
        }
    }

    fn ask(
        &self,
        dialogue: &mut Dialogue,
        question: impl Fn(&mut Dialogue) -> Result<(String, String), ApiError>,
    ) -> Result<String, ApiError> {
        let dialogue = RefCell::new(dialogue);
        let ask = || question(&mut dialogue.borrow_mut());
        collect_passphrase(self.env, Some(&ask))
    }
}
