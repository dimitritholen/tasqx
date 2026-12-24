//! Saving a setup, after a last look at what it is based on (D354).

use tasqx_core::ApiError;

use super::{Answers, Asking, Became, Remote, Seen};
use crate::sync::answers::PASSPHRASE_ENV;
use crate::sync::connection::Connection;
use crate::sync::guided::{Before, Dialogue};
use crate::sync::reason::Reason;
use crate::sync::setup::Setup;
use crate::sync::trial::{opens, Copy};

/// What the last look found.
enum Found {
    /// What was seen before.
    TheSame,
    /// A copy that the passphrase opens.
    Opens,
    /// A copy that it does not open.
    Shut(Copy),
}

impl Asking<'_> {
    /// The connection that this store has, once the person agreed that a setup
    /// with these answers takes its place.
    pub(in crate::sync) fn agrees_to_replace(
        &self,
        dialogue: &mut Dialogue,
        remote: &Remote,
        values: &tasqx_core::remote::Values,
    ) -> Result<Option<Connection>, ApiError> {
        let now = Connection::of(self.store)?;
        dialogue.agrees_to(now.as_ref(), &Connection::with(&remote.name, values))?;
        Ok(now)
    }

    /// Save these answers. The questions take a while, so it looks at the copy
    /// once more right before that. One that changed so that the passphrase does
    /// not open it any more has it asked for again. The look can take minutes,
    /// and a sync of this store goes on meanwhile: the locks of the setup are
    /// held only to compare the connection whose place this takes, and to write.
    pub(in crate::sync) fn save(
        &self,
        dialogue: &mut Dialogue,
        answers: &mut Answers,
    ) -> Result<(), ApiError> {
        loop {
            let found = self.look_again(dialogue, answers)?;
            if let Found::Shut(copy) = found {
                self.ask_again(dialogue, answers, &copy)?;
                continue;
            }
            let secret = answers.remote.secret_keys();
            let setup = Setup {
                store: self.store,
                name: &answers.remote.name,
                connector: &answers.remote.connector,
                secret: &secret,
                values: &answers.values,
                passphrase: &answers.agreed.passphrase,
            };
            setup.write(&|| {
                self.still_replaces(answers)?;
                (self.begins)()
            })?;
            if matches!(found, Found::Opens) && answers.agreed.became == Became::New {
                answers.agreed.became = Became::Joined;
            }
            return Ok(());
        }
    }

    /// That this store still has the connection that was shown as the one these
    /// answers take the place of.
    fn still_replaces(&self, answers: &Answers) -> Result<(), ApiError> {
        match &answers.shown {
            Some(shown) if Connection::of(self.store)? != *shown => Err(Reason::ConnectionChanged
                .of(ApiError::conflict(
                    "sync: another setup changed where this store syncs, while this one asked. \
                     Nothing was changed. Run it again to see where the store syncs now",
                ))),
            _ => Ok(()),
        }
    }

    fn look_again(&self, dialogue: &mut Dialogue, answers: &Answers) -> Result<Found, ApiError> {
        if answers.agreed.seen == Seen::NotLooked {
            return Ok(Found::TheSame);
        }
        match self.before(dialogue, &answers.remote, &answers.values)? {
            Before::Copy(copy) => Ok(match opens(&answers.agreed.passphrase, &copy)? {
                true => Found::Opens,
                false => Found::Shut(copy),
            }),
            _ if answers.agreed.seen == Seen::Copy => {
                Err(Reason::CopyGone.of(ApiError::bad_request(
                    "sync: the copy that this computer was to join is not there any more. \
                     Nothing was changed. See that your other computers still sync with that \
                     place, and try again",
                )))
            }
            _ => Ok(Found::TheSame),
        }
    }

    fn ask_again(
        &self,
        dialogue: &mut Dialogue,
        answers: &mut Answers,
        copy: &Copy,
    ) -> Result<(), ApiError> {
        if (self.env)(PASSPHRASE_ENV).is_some() {
            return Err(super::passphrase::not_the_one_given());
        }
        match answers.agreed.seen {
            Seen::Copy => dialogue.the_copy_has_changed(),
            _ => dialogue.a_copy_came_in(),
        }
        answers.agreed.passphrase = dialogue.passphrase_of(copy)?;
        answers.agreed.became = Became::Joined;
        answers.agreed.seen = Seen::Copy;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
