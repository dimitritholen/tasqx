//! `tasqx sync join`: an R2 setup from the join code of another computer, and
//! the code of this one (D354).

use serde_json::json;
use tasqx_core::remote::Values;
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;

use super::answers::{check_given, collect_passphrase};
use super::asking::{can_show, stdin_is_terminal, Answers, Asking, Remote, R2};
use super::connection::{settings_of, Connection};
use super::gone;
use super::guided::{Before, Dialogue};
use super::join_code::{self, SETTINGS};
use super::lock::SyncLock;
use super::person::at_hand;
use super::prompt::AtTerminal;
use super::reason::Reason;
use super::shared;
use super::state::{read_state, state_path, store_path, State};

/// Another address for R2, which the connector reads at every call and keeps
/// nowhere (D199).
pub(super) const R2_ENDPOINT_ENV: &str = "TASQX_R2_ENDPOINT";

/// The settings of a code, which nobody has seen yet. They come out through the
/// connector's description only: it may call one of them secret.
struct OfACode(Values);

impl OfACode {
    fn allowed_by(self, remote: &Remote) -> Result<Values, ApiError> {
        settings_are_public(remote)?;
        check_given(&remote.name, &remote.description.fields, &self.0)?;
        Ok(self.0)
    }
}

impl Asking<'_> {
    /// The answers that a code and its person give.
    pub(super) fn joined(&self, typed: &str) -> Result<Answers, ApiError> {
        let (remote, settings) = self.of_a_code(typed)?;
        let asks = stdin_is_terminal();
        if !asks {
            // What is missing is said before anything else is.
            self.values(&remote, settings.clone())?;
            collect_passphrase(self.env, None)?;
        }
        let mut person = at_hand();
        let mut dialogue = Dialogue {
            person: person.as_mut(),
            ctx: &self.ctx,
        };
        let now = Connection::of(self.store)?;
        dialogue.code_leads_to(&settings, self.own_address().as_deref(), now.as_ref());
        if asks {
            dialogue.agrees_to_join()?;
        }
        let values = self.values(&remote, settings)?;
        if asks {
            dialogue.gap();
        }
        let answers = self.join(&mut dialogue, remote, values)?;
        Ok(Answers {
            shown: Some(now),
            ..answers
        })
    }

    /// Where a code leads: the connector, and the settings that the code holds.
    pub(super) fn of_a_code(&self, typed: &str) -> Result<(Remote, Values), ApiError> {
        let code = OfACode(join_code::read(typed)?);
        let remote = self.remote(R2)?;
        let settings = code.allowed_by(&remote)?;
        Ok((remote, settings))
    }

    /// Join the copy that these settings lead to. A code for a bucket without
    /// one is early: a new passphrase here would not be the first computer's.
    pub(super) fn join(
        &self,
        dialogue: &mut Dialogue,
        remote: Remote,
        values: Values,
    ) -> Result<Answers, ApiError> {
        let look = |d: &mut Dialogue| match self.before(d, &remote, &values)? {
            Before::Nothing => Err(no_copy_yet()),
            found => Ok(found),
        };
        let agreed = self.passphrase(dialogue, &look)?;
        Ok(Answers {
            remote,
            values,
            agreed,
            made: None,
            shown: None,
        })
    }

    /// The join code of this store's R2 setup.
    pub(super) fn code(&self) -> Result<String, ApiError> {
        const REFUSED: &str = "no join code was made";
        // A setup that was stopped halfway is put back first (D337).
        let _store_lock = SyncLock::store(self.store, REFUSED)?;
        let Some(state) = read_state(&state_path(self.store))? else {
            return Err(ApiError::bad_request(
                "sync is not set up on this computer, so it has no join code to show. To join \
                 from this computer, give the code of the other one: `tasqx sync join <join-code>`",
            ));
        };
        if state.connector != R2 {
            return Err(ApiError::bad_request(format!(
                "only an R2 setup has a join code, and this store syncs through `{}`. For a \
                 folder, run `tasqx sync setup` on the other computer and choose the same folder",
                state.connector
            )));
        }
        let _shared_lock = SyncLock::shared(self.store, &state, REFUSED)?;
        gone::check(self.store, &state, REFUSED)?;
        shared::check(self.store, &state, REFUSED)?;
        settings_are_public(&self.remote(R2)?)?;
        join_code::write(&self.saved(&state)?)
    }

    /// Where this computer reaches R2, when that is not Cloudflare's own
    /// address. A code leaves it out: it would send whoever types the code to a
    /// server of its maker's.
    pub(super) fn own_address(&self) -> Option<String> {
        let address = (self.env)(R2_ENDPOINT_ENV)?.trim().to_string();
        (!address.is_empty()).then_some(address)
    }

    /// The settings of a code, as `tasqx-remote-r2` saved them.
    fn saved(&self, state: &State) -> Result<Values, ApiError> {
        let config = settings_of(self.store, state)?;
        let setting = |key: &str| Some((key.to_string(), config.get(key)?.as_str()?.to_string()));
        Ok(SETTINGS.into_iter().filter_map(setting).collect())
    }
}

/// The refusal of a code that is early.
pub(super) fn no_copy_yet() -> ApiError {
    Reason::NoCopy.of(ApiError::bad_request(
        "sync join: there is no tasqx copy in this bucket yet. Run `tasqx sync` on the first \
         computer, and then join again. Nothing was changed",
    ))
}

/// `tasqx sync join` without a code: this computer's own. The code is all that
/// goes to stdout.
pub(crate) fn show_code(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    let store = store_path(be)?;
    let asking = Asking::of(&store, ctx);
    let code = asking.code()?;
    if can_show() {
        let mut person = AtTerminal::new();
        Dialogue {
            person: &mut person,
            ctx: &asking.ctx,
        }
        .about_the_code(asking.own_address().is_some());
    }
    let result = json!({ "connector": R2, "join_code": code });
    Ok((result, code + "\n"))
}

/// Refuse a connector that calls a setting of a code secret: a code is shown,
/// sent and kept in a shell's history.
fn settings_are_public(remote: &Remote) -> Result<(), ApiError> {
    let secret = remote.secret_keys();
    match secret.iter().find(|key| SETTINGS.contains(&key.as_str())) {
        Some(key) => Err(ApiError::bad_request(format!(
            "sync: this connector calls {key} secret, and a join code holds no secret, so tasqx \
             makes and takes no code with it. Nothing was changed"
        ))),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
