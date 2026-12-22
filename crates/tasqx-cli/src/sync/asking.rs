//! Where the answers of `sync setup` come from: the command line, the
//! environment, a named connector's own questions, or the dialogue.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use tasqx_core::remote::{self, Connector};
use tasqx_core::ApiError;

use crate::command::SyncAction;
use crate::theme::Ctx;

use super::answers::{collect_passphrase, collect_values, Ask, AskTwice, PASSPHRASE_ENV};
use super::cloud_folders::Machine;
use super::connector::{connector_at, describe};
use super::copy_folder::{Held, Made, Stopped};
use super::guided::{Before, Dialogue, Place};
use super::looking::{held, not_here, prepare, taken};
use super::prompt::{self, AtTerminal};

/// The connector that keeps the copy in a folder.
const DIR: &str = "dir";

/// A connector that is installed, and what it said of itself.
pub(super) struct Remote {
    pub(super) name: String,
    pub(super) connector: Connector,
    pub(super) description: remote::Description,
}

impl Remote {
    /// The settings it asks for as secrets.
    pub(super) fn secret_keys(&self) -> Vec<String> {
        let secret = self.description.fields.iter().filter(|f| f.secret);
        secret.map(|f| f.key.clone()).collect()
    }
}

/// All that a setup needs to know.
pub(super) struct Answers {
    pub(super) remote: Remote,
    pub(super) values: remote::Values,
    pub(super) passphrase: String,
    /// It is for a copy that is yet to be made.
    pub(super) is_new: bool,
    /// The folder that was made for the copy, to keep once setup is done.
    pub(super) made: Option<Made>,
}

/// One `sync setup` that asks. `ctx` is laid out for stderr, where it asks.
pub(super) struct Asking<'a> {
    pub(super) store: &'a Path,
    pub(super) ctx: Ctx,
    pub(super) env: &'a dyn Fn(&str) -> Option<String>,
}

fn stdin_is_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
}

/// Whether the dialogue can be held. It shows a passphrase, which must not
/// land in the file that stderr was sent to.
fn can_show() -> bool {
    use std::io::IsTerminal;
    stdin_is_terminal() && std::io::stderr().is_terminal()
}

/// Refuse a `sync setup` that names no connector and cannot ask for one,
/// before a store is opened.
pub(crate) fn refusal(action: Option<&SyncAction>) -> Result<(), ApiError> {
    let Some(SyncAction::Setup {
        connector: None,
        set,
    }) = action
    else {
        return Ok(());
    };
    if set.is_empty() && can_show() {
        return Ok(());
    }
    let why = if set.is_empty() {
        "this is not a terminal to ask on"
    } else {
        "`--set` answers the questions of one connector"
    };
    Err(ApiError::bad_request(format!(
        "sync setup: {why}, so name the connector: `tasqx sync setup dir --set path=<folder>`, \
         or `tasqx sync setup r2`"
    )))
}

impl Asking<'_> {
    fn remote(&self, name: &str) -> Result<Remote, ApiError> {
        let connector = connector_at(self.store, name)?;
        let description = describe(&connector)?;
        let name = name.to_string();
        Ok(Remote {
            name,
            connector,
            description,
        })
    }

    /// `tasqx sync setup <connector>`.
    pub(super) fn about(&self, name: &str, given: remote::Values) -> Result<Answers, ApiError> {
        let remote = self.remote(name)?;
        let values = self.values(&remote, given)?;
        let (passphrase, is_new) = if can_show() {
            let mut person = AtTerminal::new();
            let mut dialogue = Dialogue {
                person: &mut person,
                ctx: &self.ctx,
            };
            dialogue.gap();
            self.passphrase(&mut dialogue, &|d| self.before(d, name, &values))?
        } else {
            let ask = prompt::passphrase;
            let ask = stdin_is_terminal().then_some(&ask as &AskTwice);
            (collect_passphrase(self.env, ask)?, false)
        };
        Ok(Answers {
            remote,
            values,
            passphrase,
            is_new,
            made: None,
        })
    }

    fn values(&self, remote: &Remote, given: remote::Values) -> Result<remote::Values, ApiError> {
        let ask = |f: &remote::Field| prompt::ask(f);
        let ask = stdin_is_terminal().then_some(&ask as &Ask);
        collect_values(
            &remote.name,
            &remote.description.fields,
            given,
            self.env,
            ask,
        )
    }

    /// The passphrase, and whether it is a new one: from the environment, else
    /// asked for. `look` looks at the remote, and only when there is something
    /// to ask.
    ///
    /// It looks again once a new passphrase is agreed on, which is right before
    /// the answers are saved. Setup takes a while, and another computer's copy
    /// can have come in: a new passphrase could not open that one.
    fn passphrase(
        &self,
        dialogue: &mut Dialogue,
        look: &dyn Fn(&mut Dialogue) -> Result<Before, ApiError>,
    ) -> Result<(String, bool), ApiError> {
        if (self.env)(PASSPHRASE_ENV).is_some() {
            return Ok((collect_passphrase(self.env, None)?, false));
        }
        let before = look(dialogue)?;
        if !dialogue.holds_a_copy(before)? {
            let new = self.ask(dialogue, |d| d.new_passphrase())?;
            if look(dialogue)? != Before::Copy {
                return Ok((new, true));
            }
            dialogue.a_copy_came_in();
        }
        let of_the_copy = self.ask(dialogue, |d| d.passphrase_of_the_copy())?;
        Ok((of_the_copy, false))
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

    /// Say what was set up, once it is.
    pub(super) fn done(&self, is_new: bool) {
        if is_new {
            let mut person = AtTerminal::new();
            Dialogue {
                person: &mut person,
                ctx: &self.ctx,
            }
            .is_set_up();
        }
    }

    /// What the remote of a named connector holds, as far as tasqx can see.
    fn before(
        &self,
        dialogue: &mut Dialogue,
        name: &str,
        values: &remote::Values,
    ) -> Result<Before, ApiError> {
        let folder = values.get("path").map(|p| PathBuf::from(p.trim()));
        match folder.filter(|p| name == DIR && p.is_absolute()) {
            None if name == DIR => Ok(Before::Nothing),
            None => Ok(Before::Unknown),
            Some(folder) => match held(dialogue, &folder) {
                Ok(Held::Copy) => Ok(Before::Copy),
                Ok(Held::Arriving(why)) => Err(ApiError::bad_request(not_here(&folder, &why))),
                Ok(Held::Taken(file)) => Err(ApiError::bad_request(taken(&file))),
                Err(Stopped::Cancelled(e)) => Err(e),
                // What else is wrong with the folder is the connector's to say.
                _ => Ok(Before::Nothing),
            },
        }
    }

    /// `tasqx sync setup`: the whole dialogue.
    pub(super) fn guided(&self) -> Result<Answers, ApiError> {
        let env = |key: &str| std::env::var_os(key);
        let machine = Machine {
            os: Machine::this_os(),
            env: &env,
        };
        let mut person = AtTerminal::new();
        let mut dialogue = Dialogue {
            person: &mut person,
            ctx: &self.ctx,
        };
        self.guide(&mut dialogue, &machine)
    }

    fn guide(&self, dialogue: &mut Dialogue, machine: &Machine) -> Result<Answers, ApiError> {
        let folders = machine.cloud_folders();
        let home = machine.home();
        loop {
            let folder = match dialogue.place(&folders, home.as_deref())? {
                Place::R2 => return self.guided_r2(dialogue),
                Place::Folder(folder) => folder,
            };
            let remote = self.remote(DIR)?;
            let (path, made) = match prepare(dialogue, &folder) {
                Ok(ready) => ready,
                Err(Stopped::Cancelled(e)) => return Err(e),
                Err(Stopped::Refused(why)) => {
                    dialogue.refused(&why);
                    continue;
                }
            };
            let values = remote::Values::from([("path".to_string(), path)]);
            let look = |d: &mut Dialogue| self.before(d, DIR, &values);
            let (passphrase, is_new) = self.passphrase(dialogue, &look)?;
            return Ok(Answers {
                passphrase,
                is_new,
                values,
                made: Some(made),
                remote,
            });
        }
    }

    fn guided_r2(&self, dialogue: &mut Dialogue) -> Result<Answers, ApiError> {
        let remote = self.remote("r2")?;
        let values = self.values(&remote, remote::Values::new())?;
        dialogue.gap();
        let (passphrase, is_new) = self.passphrase(dialogue, &|_| Ok(Before::Unknown))?;
        Ok(Answers {
            passphrase,
            is_new,
            values,
            made: None,
            remote,
        })
    }
}

#[cfg(test)]
mod tests;
