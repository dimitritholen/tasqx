//! `tasqx sync setup`: collect the answers, then write the setup.

use std::path::Path;

use serde_json::json;
use tasqx_core::remote::{self, Connector};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;

use super::answers::{
    collect_passphrase, collect_values, refuse_passphrase_in_set, Ask, AskTwice,
    ADVISED_PASSPHRASE_CHARS,
};
use super::connector::{connector_at, describe, remote_error, without_secrets};
use super::journal::Journal;
use super::lock::SyncLock;
use super::prompt;
use super::state::{key_path, read_state, state_path, store_path, write_key, write_state, State};

/// `tasqx sync setup <connector> [--set key=value]…`.
pub(crate) fn setup(be: &mut Backend, ctx: &Ctx, name: &str, set: &[String]) -> crate::CmdOutcome {
    let mut given = remote::Values::new();
    for pair in set {
        let Some((key, value)) = pair.split_once('=').filter(|(k, _)| !k.trim().is_empty()) else {
            return Err(ApiError::bad_request(format!(
                "--set {pair:?} is not KEY=VALUE"
            )));
        };
        given.insert(key.trim().to_string(), value.to_string());
    }
    let store = store_path(be)?;
    let connector = connector_at(&store, name)?;
    let description = describe(&connector)?;
    let interactive = {
        use std::io::IsTerminal;
        std::io::stdin().is_terminal()
    };
    let ask = |f: &remote::Field| prompt::ask(f);
    let env = |k: &str| std::env::var(k).ok();
    refuse_passphrase_in_set(&given)?;
    let given = collect_values(
        name,
        &description.fields,
        given,
        &env,
        interactive.then_some(&ask as &Ask),
    )?;
    let ask_twice = prompt::passphrase;
    let passphrase = collect_passphrase(&env, interactive.then_some(&ask_twice as &AskTwice))?;
    if passphrase.chars().count() < ADVISED_PASSPHRASE_CHARS {
        eprintln!(
            "tasqx: note: the sync passphrase is under {ADVISED_PASSPHRASE_CHARS} characters; \
             whoever holds a snapshot can try passphrases against it offline, so a longer \
             one (several words) is much harder to guess"
        );
    }
    let secret: Vec<String> = description
        .fields
        .into_iter()
        .filter(|f| f.secret)
        .map(|f| f.key)
        .collect();
    apply_setup(&store, name, &connector, &secret, given, passphrase)?;
    let result = json!({
        "connector": name,
        "connector_version": description.version,
        "state": state_path(&store).to_string_lossy(),
        "encrypted": true,
    });
    let text = crate::render::sync_set_up(ctx, &result);
    Ok((result, text))
}

/// The write behind `sync setup`: validate through the connector, then
/// persist the key and the state. The ONE implementation behind both `tasqx
/// sync setup` (above, once it has collected `given` and `passphrase` off
/// argv/env/prompt) and `config edit`'s `c` (connect) form, which collects the
/// very same two things off its own widgets — a second copy of this write is
/// exactly how a screen and its command end up disagreeing about what "set up"
/// means.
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
pub(crate) fn apply_setup(
    store: &Path,
    name: &str,
    connector: &Connector,
    secret: &[String],
    given: remote::Values,
    passphrase: String,
) -> Result<(), ApiError> {
    const REFUSED: &str = "nothing was set up";
    let _store_lock = SyncLock::store(store, REFUSED)?;
    let _connector_lock = SyncLock::connector(store, name, REFUSED)?;
    let old = read_state(&state_path(store))?;
    let journal = Journal::begin(store, name)?;
    configure(connector, name, secret, &given).map_err(|e| journal.fail(e))?;
    // The same remote set up again keeps its last sync. Another connector, or
    // this one pointed at another folder or bucket, starts with none, since
    // that version names a different remote.
    let unchanged = journal.connector_unchanged().map_err(|e| journal.fail(e))?;
    // What a sync renumbered is about this store, whatever its remote.
    let renumbered = old.as_ref().and_then(|old| old.renumbered.clone());
    let (version, synced_at) = match old {
        Some(old) if old.connector == name && unchanged => (old.version, old.synced_at),
        _ => (None, None),
    };
    write_key(&key_path(store), &passphrase).map_err(|e| journal.fail(e))?;
    let state = State {
        connector: name.to_string(),
        version,
        synced_at,
        renumbered,
    };
    write_state(&state_path(store), &state).map_err(|e| journal.fail(e))?;
    journal.finish()
}

/// `configure`, with what the connector says cleaned of the secrets in
/// `given`: a refusal is `bad_request`.
fn configure(
    connector: &Connector,
    name: &str,
    secret: &[String],
    given: &remote::Values,
) -> Result<(), ApiError> {
    let secrets: Vec<&str> = secret
        .iter()
        .filter_map(|key| given.get(key).map(String::as_str))
        .collect();
    let configured = connector.configure(given).map_err(|e| {
        // From the error itself: `remote_error` takes the control characters
        // out, and a secret has to be looked for before that too.
        let message = without_secrets(&format!("sync: {e}"), &secrets);
        ApiError {
            message,
            ..remote_error(e)
        }
    })?;
    match configured {
        remote::Configured::Rejected(error) => Err(ApiError::bad_request(format!(
            "{name} refused these settings: {}",
            without_secrets(&error, &secrets)
        ))),
        remote::Configured::Ok => Ok(()),
    }
}
