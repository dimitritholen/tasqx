//! Which passphrase a setup gets, and that it opens the copy it is for.

use std::cell::RefCell;
use std::path::PathBuf;

use tasqx_core::{remote, ApiError};

use super::{stdin_is_terminal, Asking, Became, Look, Remote, DIR, R2};
use crate::sync::answers::{collect_passphrase, AskTwice, PASSPHRASE_ENV};
use crate::sync::guided::{Before, Dialogue};
use crate::sync::looking::has_a_copy;
use crate::sync::person::at_hand;
use crate::sync::prompt;
use crate::sync::reason::Reason;
use crate::sync::trial::opens;

/// A passphrase, and what it is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::sync) struct Agreed {
    pub(in crate::sync) passphrase: String,
    pub(in crate::sync) became: Became,
    pub(in crate::sync) seen: Seen,
}

/// What the remote held when the passphrase was agreed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::sync) enum Seen {
    /// Nobody is to look again, or tasqx cannot.
    NotLooked,
    Nothing,
    Copy,
}

impl Seen {
    fn of(before: &Before) -> Seen {
        match before {
            Before::Nothing => Seen::Nothing,
            Before::Copy(_) => Seen::Copy,
            Before::Unknown => Seen::NotLooked,
        }
    }
}

/// The refusal of a passphrase that a script gave.
pub(super) fn not_the_one_given() -> ApiError {
    Reason::WrongPassphrase.of(ApiError::bad_request(format!(
        "sync: the passphrase in {PASSPHRASE_ENV} is not the one of the copy that is there. \
         Nothing was changed"
    )))
}

impl Asking<'_> {
    /// The passphrase, and what this computer becomes with it: from the
    /// environment, else asked for. `look` looks at the remote. A copy that is
    /// there has to open with it, before anything is saved (D354).
    pub(in crate::sync) fn passphrase(
        &self,
        dialogue: &mut Dialogue,
        look: &Look,
    ) -> Result<Agreed, ApiError> {
        let is_given = (self.env)(PASSPHRASE_ENV).is_some();
        // An empty one is refused before anything is looked at.
        let given = is_given.then(|| collect_passphrase(self.env, None));
        let given = given.transpose()?;
        let before = look(dialogue)?;
        let (passphrase, became) = match (given, &before) {
            (Some(given), _) => {
                let became = self.given_for(&given, &before)?;
                (given, became)
            }
            (None, _) if !dialogue.holds_a_copy(&before)? => {
                let new = self.ask(dialogue, |d| d.new_passphrase())?;
                (new, Became::New)
            }
            (None, Before::Copy(copy)) => (dialogue.passphrase_of(copy)?, Became::Joined),
            (None, _) => {
                let typed = self.ask(dialogue, |d| d.passphrase_of_the_copy())?;
                (typed, Became::Joined)
            }
        };
        Ok(Agreed {
            passphrase,
            became,
            seen: Seen::of(&before),
        })
    }

    /// The passphrase where no dialogue can be held. One that a script gives has
    /// to open the copy that is there, too (#532). Nobody is asked anything
    /// after that, so a second look before the write would find the same.
    pub(super) fn not_in_a_dialogue(
        &self,
        remote: &Remote,
        values: &remote::Values,
    ) -> Result<Agreed, ApiError> {
        let passphrase = if (self.env)(PASSPHRASE_ENV).is_some() {
            let mut person = at_hand();
            let mut dialogue = Dialogue {
                person: person.as_mut(),
                ctx: &self.ctx,
            };
            let look = |d: &mut Dialogue| self.before(d, remote, values);
            self.passphrase(&mut dialogue, &look)?.passphrase
        } else {
            let ask = prompt::passphrase;
            let ask = stdin_is_terminal().then_some(&ask as &AskTwice);
            collect_passphrase(self.env, ask)?
        };
        Ok(Agreed {
            passphrase,
            became: Became::Unsaid,
            seen: Seen::NotLooked,
        })
    }

    /// What the remote holds, as far as tasqx can see before it is set up.
    pub(in crate::sync) fn before(
        &self,
        dialogue: &mut Dialogue,
        remote: &Remote,
        values: &remote::Values,
    ) -> Result<Before, ApiError> {
        match remote.name.as_str() {
            DIR => {
                let folder = values.get("path").map(|p| PathBuf::from(p.trim()));
                let folder = folder.filter(|p| p.is_absolute());
                // What is wrong with the path is the connector's to say.
                if !folder.map_or(Ok(false), |f| has_a_copy(dialogue, &f))? {
                    return Ok(Before::Nothing);
                }
            }
            R2 => {}
            _ => return Ok(Before::Unknown),
        }
        let copy = (self.fetch)(dialogue, remote, values)?;
        Ok(copy.map_or(Before::Nothing, Before::Copy))
    }

    /// What a passphrase from the environment makes of this computer.
    fn given_for(&self, given: &str, before: &Before) -> Result<Became, ApiError> {
        match before {
            Before::Copy(copy) if !opens(given, copy)? => Err(not_the_one_given()),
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
