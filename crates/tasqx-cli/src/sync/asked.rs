//! `tasqx sync setup --asked` (D381): one step of a setup for the desktop app.
//! The daemon starts it, writes the question to its stdin and reads the answer
//! from its stdout.
//!
//! The checks and the write are those of `tasqx sync setup` in a terminal:
//! [`Asking`] looks, tries the passphrase and looks again, and `Setup::write`
//! writes. What a person types comes from the question, through the same
//! replaceable environment that a script uses, so no `TASQX_SYNC_*` of whoever
//! started the daemon counts.
//!
//! It ends when its stdin does. Before a write that is at once, and nothing was
//! changed. A write that has begun gets a moment to finish; cut off after that,
//! its journal puts the old connection back (D337).

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tasqx_core::remote::Values;
use tasqx_core::ApiError;

use super::answers::{collect_passphrase, secret_env, PASSPHRASE_ENV, SECRET_ENV_PREFIX};
use super::asking::{Agreed, Answers, Asking, Became, Seen};
use super::automatic::{with_the_daemon, Gate, Hold};
use super::connection::Connection;
use super::disconnect::disconnect;
use super::guided::{Before, Dialogue};
use super::join_code::spelled_out;
use super::joining::no_copy_yet;
use super::lock::SyncLock;
use super::person::Nobody;
use super::reason::Reason;
use super::state::{journal_path, store_path};
use super::trial::fetch;
use crate::backend::Backend;
use crate::theme::Ctx;
use place::{PathIs, Place};
use question::{Question, Shown, To};
use shown::{address, is_same, shown};
use words::MOVED;

mod place;
mod question;
mod shown;
mod words;

/// Answer the one question on stdin.
pub(crate) fn setup_asked(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    let question = question::read(std::io::stdin().lock())?;
    let gate = Arc::new(Gate::open());
    with_the_daemon(Arc::clone(&gate));
    let typed = question.secrets();
    let store = store_path(be).map_err(|e| words::told(&words::secrets(None, &typed), e))?;
    let secrets = words::secrets(Some(&store), &typed);
    let setup = Asked {
        store: &store,
        ctx,
        typed: &typed,
        write: Write {
            gate: &gate,
            held: RefCell::default(),
        },
    };
    let did = setup.answer(&question);
    let did = did.map_err(|e| words::told(&secrets, e))?;
    let text = format!("{did}\n");
    Ok((did, text))
}

struct Asked<'a> {
    store: &'a Path,
    ctx: &'a Ctx,
    /// The secrets of the question.
    typed: &'a Values,
    write: Write<'a>,
}

/// The write, which the end of stdin does not cut off at once.
struct Write<'a> {
    gate: &'a Gate,
    held: RefCell<Option<Hold<'a>>>,
}

impl Write<'_> {
    /// From here on it is finished.
    fn begins(&self) -> Result<(), ApiError> {
        *self.held.borrow_mut() = Some(self.gate.hold()?);
        Ok(())
    }

    /// It is done. All that is left is to say so.
    fn is_done(&self) {
        if let Some(held) = self.held.take() {
            held.has_sent();
        }
    }
}

impl Asked<'_> {
    fn answer(&self, question: &Question) -> Result<Value, ApiError> {
        match question {
            Question::Look(to) => self.look(to),
            Question::Save(to) => self.save(to),
            Question::Code(code) => self.code(code.code.as_deref()),
            Question::Disconnect(it) => self.disconnect(it.shown.as_ref().map(|s| &s.now)),
        }
    }

    /// Ask as [`Asking`] does, of nobody. `expects`: whether a copy is there, for
    /// who has seen that already.
    fn asking<T>(
        &self,
        expects: Option<bool>,
        run: impl FnOnce(&Asking, &mut Dialogue) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let env = |name: &str| env_of(self.typed, name);
        let usual = Asking::of(self.store, self.ctx);
        let asking = Asking {
            env: &env,
            fetch: &|dialogue, remote, values| match fetch(dialogue, remote, values)? {
                Some(_) if expects == Some(false) => Err(copy_arrived()),
                found => Ok(found),
            },
            begins: &|| self.write.begins(),
            ..usual
        };
        let mut dialogue = Dialogue {
            person: &mut Nobody,
            ctx: self.ctx,
        };
        run(&asking, &mut dialogue)
    }

    fn look(&self, to: &To) -> Result<Value, ApiError> {
        let now = self.now()?;
        self.asking(None, |asking, dialogue| {
            let place = Place::of(asking, dialogue, to, PathIs::Typed)?;
            let before = asking.before(dialogue, &place.remote, &place.values)?;
            let is_there = before != Before::Nothing;
            if !is_there && to.code.is_some() {
                return Err(no_copy_yet());
            }
            let new = Connection::with(&place.remote.name, &place.values);
            Ok(json!({
                "step": "look",
                "connector": place.remote.name,
                "path": place.path(),
                "copy": is_there,
                "address": address(asking, &new),
                "now": shown(now.as_ref()),
                "same_place": is_same(now.as_ref(), &new),
            }))
        })
    }

    fn save(&self, to: &To) -> Result<Value, ApiError> {
        let Some(Shown { now, copy }) = &to.shown else {
            return Err(ApiError::bad_request(
                "sync setup: a save needs what the look before it answered, in `shown`",
            ));
        };
        let replaces = self.now()?;
        self.is_still(replaces.as_ref(), now)?;
        if to.code.is_some() && !copy {
            return Err(no_copy_yet());
        }
        self.asking(Some(*copy), |asking, dialogue| {
            let agreed = self.agreed(asking, *copy)?;
            let place = Place::of(asking, dialogue, to, PathIs::Agreed)?;
            let mut answers = Answers {
                remote: place.remote,
                values: place.values,
                agreed,
                made: place.made,
                shown: Some(replaces),
            };
            asking.save(dialogue, &mut answers)?;
            self.write.is_done();
            if let Some(made) = answers.made {
                made.keep();
            }
            Ok(json!({
                "step": "save",
                "connector": answers.remote.name,
                "joined": answers.agreed.became == Became::Joined,
            }))
        })
    }

    /// The passphrase of the question, for what the person saw. It is tried in
    /// the one look right before the write.
    fn agreed(&self, asking: &Asking, copy: bool) -> Result<Agreed, ApiError> {
        if (asking.env)(PASSPHRASE_ENV).is_none() {
            return Err(ApiError::bad_request(
                "sync setup: the passphrase is missing. Nothing was changed",
            ));
        }
        let (became, seen) = match copy {
            true => (Became::Joined, Seen::Copy),
            false => (Became::New, Seen::Nothing),
        };
        Ok(Agreed {
            passphrase: collect_passphrase(asking.env, None)?,
            became,
            seen,
        })
    }

    fn code(&self, typed: Option<&str>) -> Result<Value, ApiError> {
        self.asking(None, |asking, _| {
            let Some(typed) = typed else {
                return Ok(json!({
                    "step": "code",
                    "join_code": asking.code()?,
                    "address": asking.own_address().map(|a| spelled_out(&a)),
                }));
            };
            let (remote, values) = asking.of_a_code(typed)?;
            let new = Connection::with(&remote.name, &values);
            let now = self.now()?;
            // To look at only. Anybody can make a code, so no character in it is
            // unseen or looks like another.
            let values = values.iter().map(|(k, v)| (k.clone(), spelled_out(v)));
            Ok(json!({
                "step": "code",
                "connector": remote.name,
                "values": values.collect::<Values>(),
                "address": address(asking, &new),
                "now": shown(now.as_ref()),
                "same_place": is_same(now.as_ref(), &new),
            }))
        })
    }

    fn disconnect(&self, seen: Option<&Value>) -> Result<Value, ApiError> {
        disconnect(self.store, &|| {
            if let Some(seen) = seen {
                self.is_still(Connection::of(self.store)?.as_ref(), seen)?;
            }
            self.write.begins()
        })?;
        self.write.is_done();
        Ok(json!({ "step": "disconnect" }))
    }

    /// Where the store syncs. What a killed setup left halfway is put back
    /// first, as it is no place that anybody chose.
    fn now(&self) -> Result<Option<Connection>, ApiError> {
        if journal_path(self.store).exists() {
            SyncLock::store(self.store, "nothing was changed")?;
        }
        Connection::of(self.store)
    }

    /// Refused unless `now` is what the person has `seen`.
    fn is_still(&self, now: Option<&Connection>, seen: &Value) -> Result<(), ApiError> {
        if shown(now) == *seen {
            return Ok(());
        }
        Err(Reason::ConnectionChanged.of(ApiError::conflict(MOVED)))
    }
}

fn copy_arrived() -> ApiError {
    Reason::CopyArrived.of(ApiError::bad_request(
        "sync: the copy of another computer has just arrived there. It has a passphrase already, \
         so the new one is not used. Nothing was changed",
    ))
}

/// The environment that a setup reads its answers from. What begins as those do
/// is only what the question brings.
fn env_of(secrets: &Values, name: &str) -> Option<String> {
    if !name.starts_with(SECRET_ENV_PREFIX) {
        return std::env::var(name).ok();
    }
    let mut given = secrets.iter();
    given
        .find(|(key, _)| secret_env(key) == name)
        .map(|(_, secret)| secret.clone())
}
