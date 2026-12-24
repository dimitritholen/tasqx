//! Where the answers of `sync setup` come from: the command line, the
//! environment, a named connector's own questions, or the dialogue.

use std::path::Path;

use tasqx_core::remote::{self, Connector};
use tasqx_core::ApiError;

use crate::command::SyncAction;
use crate::theme::{detect_stderr_cols, Caps, Ctx};

use super::answers::{collect_passphrase, collect_values, Ask, AskTwice, PASSPHRASE_ENV};
use super::automatic;
use super::cloud_folders::Machine;
use super::connection::Connection;
use super::connector::{connector_at, describe};
use super::copy_folder::{Made, Stopped};
use super::guided::{Before, Dialogue, Place};
use super::join_code;
use super::looking::prepare;
use super::prompt::{self, AtTerminal};
use super::trial::{fetch, Fetch};
pub(super) use passphrase::{Agreed, Seen};

/// The connector that keeps the copy in a folder.
pub(super) const DIR: &str = "dir";

/// The connector that keeps it in a Cloudflare R2 bucket.
pub(super) const R2: &str = "r2";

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

/// What this computer is, once it is set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Became {
    /// The first one, of a copy that is yet to be made.
    New,
    /// One more, of a copy that is there.
    Joined,
    /// Not known, because the passphrase was given and nobody was asked.
    Unsaid,
}

/// Looks at what the remote holds.
type Look<'a> = dyn Fn(&mut Dialogue) -> Result<Before, ApiError> + 'a;

/// All that a setup needs to know.
pub(super) struct Answers {
    pub(super) remote: Remote,
    pub(super) values: remote::Values,
    pub(super) agreed: Agreed,
    /// The folder that was made for the copy, to keep once setup is done.
    pub(super) made: Option<Made>,
    /// The connection that was shown as the one this takes the place of. `None`
    /// when nobody was shown any.
    pub(super) shown: Option<Option<Connection>>,
}

/// One `sync setup` that asks. `ctx` is laid out for stderr, where it asks.
pub(super) struct Asking<'a> {
    pub(super) store: &'a Path,
    pub(super) ctx: Ctx,
    pub(super) env: &'a dyn Fn(&str) -> Option<String>,
    pub(super) fetch: &'a Fetch<'a>,
}

pub(super) fn stdin_is_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
}

/// Whether the dialogue can be held. It shows a passphrase, which must not
/// land in the file that stderr was sent to.
pub(super) fn can_show() -> bool {
    use std::io::IsTerminal;
    stdin_is_terminal() && std::io::stderr().is_terminal()
}

/// Refuse, before a store is opened, a `sync setup` that names no connector
/// and cannot ask for one, and a `sync join` with a mistake in its code.
pub(crate) fn refusal(action: Option<&SyncAction>) -> Result<(), ApiError> {
    let set = match action {
        Some(SyncAction::Setup {
            connector: None,
            set,
        }) => set,
        Some(SyncAction::Join { code }) if !code.is_empty() => {
            return join_code::read(&code.join(" ")).map(|_| ());
        }
        _ => return Ok(()),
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

impl<'a> Asking<'a> {
    /// The questions about `store`, laid out for stderr, where they are asked.
    pub(super) fn of(store: &'a Path, ctx: &Ctx) -> Asking<'a> {
        let caps = Caps::detect_stderr();
        Asking {
            store,
            ctx: Ctx::new(ctx.theme.clone(), caps).with_cols(detect_stderr_cols()),
            env: &|k| std::env::var(k).ok(),
            fetch: &fetch,
        }
    }
}

impl Asking<'_> {
    pub(super) fn remote(&self, name: &str) -> Result<Remote, ApiError> {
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
        // A script gives the passphrase, and its remote is not looked at.
        let asks = can_show() && (self.env)(PASSPHRASE_ENV).is_none();
        let mut shown = None;
        let agreed = if asks {
            let mut person = AtTerminal::new();
            let mut dialogue = Dialogue {
                person: &mut person,
                ctx: &self.ctx,
            };
            dialogue.gap();
            shown = Some(self.agrees_to_replace(&mut dialogue, &remote, &values)?);
            self.passphrase(&mut dialogue, &|d| self.before(d, &remote, &values))?
        } else {
            let ask = prompt::passphrase;
            let ask = stdin_is_terminal().then_some(&ask as &AskTwice);
            Agreed {
                passphrase: collect_passphrase(self.env, ask)?,
                became: Became::Unsaid,
                seen: Seen::NotLooked,
            }
        };
        Ok(Answers {
            remote,
            values,
            agreed,
            made: None,
            shown,
        })
    }

    pub(super) fn values(
        &self,
        remote: &Remote,
        given: remote::Values,
    ) -> Result<remote::Values, ApiError> {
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

    /// Say what is left to do, once it is set up. For a person: a script that
    /// gave its answers has not asked.
    pub(super) fn done(&self, name: &str, became: Became) {
        if became == Became::Unsaid || !can_show() {
            return;
        }
        let mut person = AtTerminal::new();
        let mut dialogue = Dialogue {
            person: &mut person,
            ctx: &self.ctx,
        };
        match became {
            Became::Joined => dialogue.has_joined(),
            // A code that cannot be made now can be asked for later.
            _ => match (name == R2).then(|| self.code().ok()).flatten() {
                Some(code) => dialogue.is_set_up_with(&code, self.own_address().is_some()),
                None => dialogue.is_set_up(),
            },
        }
        self.offer_automatic(&mut dialogue, name);
    }

    /// Once, and not to who has it on. What cannot be written is said: the
    /// setup itself is done.
    fn offer_automatic(&self, dialogue: &mut Dialogue, name: &str) {
        if automatic::is_on() {
            return;
        }
        let in_shell = automatic::only_in_the_environment(name, self.env);
        if !dialogue.syncs_by_itself(&in_shell) {
            return dialogue.will_not_sync_by_itself();
        }
        match automatic::turn(true) {
            Ok(()) => dialogue.will_sync_by_itself(),
            Err(e) => dialogue.refused(&format!("Automatic sync is not on: {}", e.message)),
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
        let now = Connection::of(self.store)?;
        loop {
            let folder = match dialogue.place(&folders, home.as_deref(), now.as_ref())? {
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
            let look = |d: &mut Dialogue| self.before(d, &remote, &values);
            let agreed = self.passphrase(dialogue, &look)?;
            return Ok(Answers {
                agreed,
                values,
                made: Some(made),
                remote,
                shown: Some(now),
            });
        }
    }

    fn guided_r2(&self, dialogue: &mut Dialogue) -> Result<Answers, ApiError> {
        let remote = self.remote(R2)?;
        let values = self.values(&remote, remote::Values::new())?;
        dialogue.gap();
        let shown = Some(self.agrees_to_replace(dialogue, &remote, &values)?);
        let look = |d: &mut Dialogue| self.before(d, &remote, &values);
        let agreed = self.passphrase(dialogue, &look)?;
        Ok(Answers {
            agreed,
            values,
            made: None,
            remote,
            shown,
        })
    }
}

mod passphrase;
mod saving;
#[cfg(test)]
pub(super) mod tests;
