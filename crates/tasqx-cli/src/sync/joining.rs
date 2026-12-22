//! `tasqx sync join`: an R2 setup from the join code of another computer, and
//! the code of this one (D354).

use serde_json::{json, Value};
use tasqx_core::remote::{self, Values};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;

use super::answers::collect_passphrase;
use super::asking::{can_show, stdin_is_terminal, Answers, Asking, Remote, R2};
use super::connector::remote_error;
use super::guided::{Before, Dialogue};
use super::join_code::{self, SETTINGS};
use super::lock::SyncLock;
use super::person::{Nobody, Person};
use super::prompt::AtTerminal;
use super::state::{read_state, state_path, store_path};

/// Another address for R2, which the connector reads at every call and keeps
/// nowhere (D199).
const R2_ENDPOINT_ENV: &str = "TASQX_R2_ENDPOINT";

impl Asking<'_> {
    /// The answers that a code and its person give.
    pub(super) fn joined(&self, typed: &str) -> Result<Answers, ApiError> {
        let settings = join_code::read(typed)?;
        let remote = self.remote(R2)?;
        let asks = stdin_is_terminal();
        let mut person: Box<dyn Person> = match asks {
            true => Box::new(AtTerminal::new()),
            false => {
                // What is missing is said before anything else is.
                self.values(&remote, settings.clone())?;
                collect_passphrase(self.env, None)?;
                Box::new(Nobody)
            }
        };
        let mut dialogue = Dialogue {
            person: person.as_mut(),
            ctx: &self.ctx,
        };
        let now = read_state(&state_path(self.store))?.map(|state| state.connector);
        dialogue.code_leads_to(&settings, now.as_deref());
        if asks {
            dialogue.agrees_to_join()?;
        }
        let values = self.values(&remote, settings)?;
        if asks {
            dialogue.gap();
        }
        self.join(&mut dialogue, remote, values)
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
            Before::Nothing => Err(ApiError::bad_request(
                "sync join: there is no tasqx copy in this bucket yet. Run `tasqx sync` on the \
                 first computer, and then join again. Nothing was changed",
            )),
            found => Ok(found),
        };
        let (passphrase, became) = self.passphrase(dialogue, &look)?;
        Ok(Answers {
            remote,
            values,
            passphrase,
            became,
            made: None,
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
        let _connector_lock = SyncLock::connector(self.store, R2, REFUSED)?;
        let secret = self.remote(R2)?.secret_keys();
        if let Some(key) = secret.iter().find(|key| SETTINGS.contains(&key.as_str())) {
            return Err(ApiError::bad_request(format!(
                "sync: this connector calls {key} secret, so no join code can be made with it"
            )));
        }
        join_code::write(&self.saved()?)
    }

    /// The settings of a code, as `tasqx-remote-r2` saved them. The protocol
    /// has no verb that asks (D198), and its file holds no secret (D199).
    fn saved(&self) -> Result<Values, ApiError> {
        let dir = remote::state_dir(self.store, R2).map_err(remote_error)?;
        let bytes = std::fs::read(dir.join("config.json")).unwrap_or_default();
        let config: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let setting = |key: &str| Some((key.to_string(), config.get(key)?.as_str()?.to_string()));
        Ok(SETTINGS.into_iter().filter_map(setting).collect())
    }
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
        .about_the_code(has_own_address());
    }
    let result = json!({ "connector": R2, "join_code": code });
    Ok((result, code + "\n"))
}

/// Whether this computer reaches R2 at another address, which a code leaves
/// out: it would send whoever types the code to a server of its maker's.
pub(super) fn has_own_address() -> bool {
    std::env::var_os(R2_ENDPOINT_ENV).is_some_and(|address| !address.is_empty())
}

#[cfg(test)]
mod tests;
