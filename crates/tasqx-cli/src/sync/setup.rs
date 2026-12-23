//! `tasqx sync setup`: collect the answers, then write the setup.

use std::path::Path;

use serde_json::json;
use tasqx_core::remote::{self, Connector};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;

use super::answers::{refuse_passphrase_in_set, ADVISED_PASSPHRASE_CHARS};
use super::asking::{Answers, Asking};
use super::automatic;
use super::connector::{remote_error_without, secrets_it_sees, without_secrets};
use super::guided::Dialogue;
use super::journal::Journal;
use super::lock::SyncLock;
use super::person::at_hand;
use super::setup_id;
use super::state::{key_path, read_state, state_path, store_path, write_key, write_state, State};

/// `tasqx sync setup [<connector>] [--set key=value]…`. Without a connector it
/// asks where the copy goes, and first offers the cloud folders on this
/// computer (D352).
pub(crate) fn setup(
    be: &mut Backend,
    ctx: &Ctx,
    name: Option<&str>,
    set: &[String],
) -> crate::CmdOutcome {
    let given = parse_set(set)?;
    refuse_passphrase_in_set(&given)?;
    let store = store_path(be)?;
    let asking = Asking::of(&store, ctx);
    let answers = match name {
        Some(name) => asking.about(name, given)?,
        None => asking.guided()?,
    };
    set_up(&asking, ctx, answers)
}

/// `tasqx sync join <join-code>`: the R2 setup of another computer, here (D354).
pub(crate) fn join(be: &mut Backend, ctx: &Ctx, code: &str) -> crate::CmdOutcome {
    let store = store_path(be)?;
    let asking = Asking::of(&store, ctx);
    let answers = asking.joined(code)?;
    set_up(&asking, ctx, answers)
}

fn set_up(asking: &Asking, ctx: &Ctx, mut answers: Answers) -> crate::CmdOutcome {
    advise_on(&answers.agreed.passphrase);
    let mut person = at_hand();
    let mut dialogue = Dialogue {
        person: person.as_mut(),
        ctx: &asking.ctx,
    };
    asking.save(&mut dialogue, &mut answers)?;
    let Answers {
        remote,
        made,
        agreed,
        ..
    } = answers;
    if let Some(made) = made {
        made.keep();
    }
    asking.done(&remote.name, agreed.became);
    let result = json!({
        "connector": remote.name,
        "connector_version": remote.description.version,
        "state": state_path(asking.store).to_string_lossy(),
        "encrypted": true,
    });
    let text = crate::render::sync_set_up(ctx, &result);
    Ok((result, text))
}

fn advise_on(passphrase: &str) {
    if passphrase.chars().count() < ADVISED_PASSPHRASE_CHARS {
        eprintln!(
            "tasqx: note: the sync passphrase is under {ADVISED_PASSPHRASE_CHARS} characters; \
             whoever holds a snapshot can try passphrases against it offline, so a longer \
             one (several words) is much harder to guess"
        );
    }
}

/// Each `KEY=VALUE` of `--set`.
fn parse_set(set: &[String]) -> Result<remote::Values, ApiError> {
    let mut given = remote::Values::new();
    for pair in set {
        let Some((key, value)) = pair.split_once('=').filter(|(k, _)| !k.trim().is_empty()) else {
            return Err(ApiError::bad_request(format!(
                "--set {pair:?} is not KEY=VALUE"
            )));
        };
        given.insert(key.trim().to_string(), value.to_string());
    }
    Ok(given)
}

/// [`Setup::write`] of `config edit`'s `c` (connect) form, which showed nothing
/// to compare with.
pub(crate) fn apply_setup(
    store: &Path,
    name: &str,
    connector: &Connector,
    secret: &[String],
    given: remote::Values,
    passphrase: String,
) -> Result<(), ApiError> {
    Setup {
        store,
        name,
        connector,
        secret,
        values: &given,
        passphrase: &passphrase,
    }
    .write(&|| Ok(()))
}

/// The write behind `sync setup`: validate through the connector, then
/// persist the key and the state. The ONE implementation behind both `tasqx
/// sync setup` (once it has collected `values` and `passphrase` off
/// argv/env/prompt) and `config edit`'s form, which collects the very same two
/// things off its own widgets — a second copy of this write is exactly how a
/// screen and its command end up disagreeing about what "set up" means.
///
/// What the connector says of these settings is cleaned here, for both: a
/// refusal is `bad_request`, and nothing else it can answer is. The passphrase
/// is not among the secrets looked for, because no connector is ever sent it.
///
/// `secret` holds the keys of the fields that were asked for as secrets, from
/// the `describe` the user answered: asked again, the connector may say less.
///
/// It holds the store's lock and the connector's throughout, and keeps a
/// journal: a setup that fails, or is killed, halfway is put back whole
/// (D337).
pub(super) struct Setup<'a> {
    pub(super) store: &'a Path,
    pub(super) name: &'a str,
    pub(super) connector: &'a Connector,
    pub(super) secret: &'a [String],
    pub(super) values: &'a remote::Values,
    pub(super) passphrase: &'a str,
}

impl Setup<'_> {
    /// `may` runs once the locks are held and before the first change. Nothing
    /// is written when it refuses. A sync waits 5 seconds for these locks, so it
    /// asks nobody and reads no remote.
    pub(super) fn write(&self, may: &dyn Fn() -> Result<(), ApiError>) -> Result<(), ApiError> {
        const REFUSED: &str = "nothing was set up";
        let _store_lock = SyncLock::store(self.store, REFUSED)?;
        let _connector_lock = SyncLock::connector(self.store, self.name, REFUSED)?;
        may()?;
        self.write_locked()
    }

    fn write_locked(&self) -> Result<(), ApiError> {
        let Setup { store, name, .. } = *self;
        let old = read_state(&state_path(store))?;
        let journal = Journal::begin(store, name)?;
        setup_id::renew(store, name).map_err(|e| journal.fail(e))?;
        configure(self.connector, name, self.secret, self.values).map_err(|e| journal.fail(e))?;
        // The same remote set up again keeps its last sync. Another connector, or
        // this one pointed at another folder or bucket, starts with none, since
        // that version names a different remote.
        let unchanged = journal.connector_unchanged().map_err(|e| journal.fail(e))?;
        // What a sync renumbered is about this store, whatever its remote.
        let renumbered = old.as_ref().and_then(|old| old.renumbered.clone());
        let old = old.filter(|old| old.connector == name && unchanged);
        write_key(&key_path(store), self.passphrase).map_err(|e| journal.fail(e))?;
        let settings = automatic::mark(store, name).map_err(|e| journal.fail(e))?;
        let state = State {
            connector: name.to_string(),
            version: old.as_ref().and_then(|old| old.version.clone()),
            synced_at: old.as_ref().and_then(|old| old.synced_at.clone()),
            // The passphrase can be another one, so the next automatic sync
            // opens the copy even when nothing changed.
            event: None,
            settings,
            renumbered,
        };
        write_state(&state_path(store), &state).map_err(|e| journal.fail(e))?;
        journal.finish()?;
        automatic::forget(store);
        Ok(())
    }
}

/// `configure`, with what the connector says cleaned of the secrets it sees: a
/// refusal is `bad_request`.
pub(super) fn configure(
    connector: &Connector,
    name: &str,
    secret: &[String],
    given: &remote::Values,
) -> Result<(), ApiError> {
    let secrets = secrets_it_sees(secret, given, &|name| std::env::var(name).ok());
    let configured = connector
        .configure(given)
        .map_err(|e| remote_error_without(e, &secrets))?;
    match configured {
        remote::Configured::Rejected(error) => Err(ApiError::bad_request(format!(
            "{name} refused these settings: {}",
            without_secrets(
                &error,
                &secrets.iter().map(String::as_str).collect::<Vec<_>>()
            )
        ))),
        remote::Configured::Ok => Ok(()),
    }
}

#[cfg(all(test, unix))]
mod tests;
