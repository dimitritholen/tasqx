//! `tasqx sync` (D201): one store, one remote, and a loop of pull, merge, push.
//!
//! The local SQLite file stays the store. The remote is a connector
//! (`tasqx-remote-<name>` on PATH, D198) that holds snapshots — whole
//! `store.export` documents — and `sync` is a client of the same dispatch as
//! every other verb: it merges through `store.import` with `merge: true`
//! (D185, D189, D197) and reads the result back through `store.export`, both
//! via [`Backend`], so a running daemon stays the single writer and nothing
//! here opens the store beside it. Both are handed a FILE path (`path`,
//! `out_path`), never the document inline: a real store's export is several
//! megabytes and a daemon refuses a request frame over 1 MiB.
//!
//! The store's remote is its own: `sync setup` records the connector's name
//! in `<store>.sync.json` beside the store, where each sync then records the
//! version and time it left the remote at, and the numbers that the last sync to
//! change any has changed here ([`renumbered`]). Nothing about that connection
//! is in `config.toml`, so two stores on one machine can sync to two remotes.
//! Whether the daemon syncs by itself is ([`automatic`], D366).
//!
//! One attempt:
//!
//! 1. pull into a fresh working directory (a connector may write a fixed file
//!    name, so no attempt reuses another's);
//! 2. merge EVERY snapshot the pull returned, in order — a push supersedes all
//!    of them (D198), so one left unmerged would be lost;
//! 3. export, and push with `expected_version` = the first snapshot's version
//!    (`None` when the remote was empty). When the pull returned exactly one
//!    snapshot and the export equals it apart from each task's `_rev` and
//!    `urgency`, nothing is pushed: the remote already holds this store.
//!
//! A conflict means another machine pushed between 1 and 3; the loop starts
//! over at 1, at most `run_loop::MAX_ATTEMPTS` times. Merging is idempotent, so
//! what an abandoned attempt merged stays merged and costs nothing when pulled
//! again. The last synced version and time are recorded only after an
//! attempt ends with the remote holding this store; what a merge renumbered is
//! recorded straight after that merge, since no later sync will say it.
//!
//! **The snapshot boundary.** A connector only ever holds ciphertext (D202).
//! `open_snapshots` and `push_snapshot` in [`snapshots`] are the only two places
//! bytes cross between this store and the remote: the push seals the export with
//! the store's sync passphrase ([`seal`]) before the connector is handed the
//! file, and the pull opens every snapshot before any of them is merged —
//! one that is plaintext, altered, truncated or sealed under another
//! passphrase stops the sync with nothing from that pull merged. The opened
//! document is written to a file of its own in the attempt's private working
//! directory, since that file is what `store.import` reads. The passphrase is
//! `<store>.sync.key` beside the store, 0600, never in `<store>.sync.json`.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tasqx_core::remote::{self, Connector, Limits};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;

mod answers;
mod asking;
mod automatic;
mod changed;
mod cloud_folders;
mod connection;
mod connector;
mod copy_folder;
mod facts;
mod gone;
mod guided;
mod join_code;
mod joining;
mod journal;
mod kept_in;
mod layout;
mod lock;
mod looking;
mod naming;
mod own;
mod person;
mod prompt;
mod renumbered;
mod run_loop;
mod seal;
mod secret_screen;
mod setup;
mod setup_id;
mod shared;
mod snapshots;
mod state;
#[cfg(test)]
mod tests;
mod trial;
mod turns;
mod two_passphrases;
mod word_passphrase;

pub(crate) use asking::refusal as setup_refusal;
pub(crate) use automatic::{
    forget as forget_automatic, keep, run as run_automatic, told_when_set, Times,
};
pub(crate) use connection::settings_of;
pub(crate) use connector::{connector_at, describe, short_version};
pub(crate) use joining::show_code;
pub(crate) use lock::SyncLock;
pub(crate) use setup::{apply_setup, join, setup};
pub(crate) use shared::leave as leave_shared;
pub(crate) use state::{key_path, read_key, read_state, state_path, store_path, State};

use automatic::Gate;
use connection::Connection;
use lock::By;
use run_loop::{run_loop, Connected, Synced, Tally};
use seal::SyncKey;

fn io_error(what: String) -> impl FnOnce(std::io::Error) -> ApiError {
    move |e| ApiError::internal(format!("sync: {what}: {e}"))
}

/// `tasqx sync`.
pub(crate) fn run(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    let store = store_path(be)?;
    let result = sync_once(be, &store, By::Person, &Arc::new(Gate::open()))?;
    let text = crate::render::synced(ctx, &result);
    Ok((result, text))
}

const REFUSED: &str = "nothing was synced";

/// Sync `store`, keep how it went and answer it.
fn sync_once(be: &mut Backend, store: &Path, by: By, gate: &Arc<Gate>) -> Result<Value, ApiError> {
    let (_lock, ended) = match SyncLock::store_by(by, store, REFUSED) {
        Ok(lock) => (Some(lock), sync_locked(be, store, by, gate)),
        Err(e) => (None, Err(e)),
    };
    automatic::keep_how(store, by, &ended);
    ended
}

/// The sync itself, with the store's lock held.
fn sync_locked(
    be: &mut Backend,
    store: &Path,
    by: By,
    gate: &Arc<Gate>,
) -> Result<Value, ApiError> {
    let before = read_state(&state_path(store))?.ok_or_else(not_set_up)?;
    let name = before.connector.clone();
    let _shared = SyncLock::shared_by(by, store, &before, REFUSED)?;
    if by == By::Itself {
        automatic::heed(gate, lock::locks(store, &before)?);
    }
    gone::check(store, &before, REFUSED)?;
    shared::check(store, &before, REFUSED)?;
    let dir = before.dir(store)?;
    let settings = automatic::mark(&dir, &name)?;
    if by == By::Itself {
        automatic::are_confirmed(&before, settings.as_deref())?;
    }
    let key = key_of(store, &name)?;
    let remote = connected(&dir, &name)?;
    let mut tally = Tally::new(store, before).by(by).through(gate);
    let ended = run_loop(be, &remote, &std::env::temp_dir(), &key, &mut tally);
    if ended.is_ok() {
        // Not before it: an id that no state has the mark of says that another
        // store was set up in the shared folder.
        let confirmed = settings.or_else(|| automatic::confirm(&dir, &name).ok().flatten());
        tally.renumbered.state.settings = confirmed;
    }
    finish(be, ended, tally)
}

/// The connector `name` with the settings in the folder `dir`.
fn connected(dir: &Path, name: &str) -> Result<Connected, ApiError> {
    let connector = Connector::find(name, dir.to_path_buf()).map_err(connector::remote_error)?;
    let limits = Limits {
        timeout: remote::TRANSFER_TIMEOUT,
        ..Limits::default()
    };
    Ok(Connected {
        connector: connector.with_limits(limits),
        folder: Connection::saved(dir, name).folder().map(Into::into),
    })
}

fn key_of(store: &Path, name: &str) -> Result<SyncKey, ApiError> {
    let passphrase = read_key(&key_path(store))?.ok_or_else(|| {
        ApiError::bad_request(format!(
            "sync: this store has no sync passphrase, so its snapshots cannot be encrypted \
             (it was set up before sync encrypted them): run `tasqx sync setup {name}` again \
             to set one"
        ))
    })?;
    Ok(SyncKey::new(passphrase))
}

/// Record in the store's state how a sync ended, and answer it.
fn finish(
    be: &mut Backend,
    ended: Result<Synced, ApiError>,
    mut tally: Tally,
) -> Result<Value, ApiError> {
    let record = &mut tally.renumbered;
    let ended = match ended {
        Ok(synced) => record.synced(be, &synced).map(|()| synced),
        Err(e) => {
            record.failed();
            Err(e)
        }
    };
    match ended {
        Ok(synced) => Ok(answer(be, &synced, &tally)),
        Err(e) => Err(tally.renumbered.explain(be, e)),
    }
}

/// What a sync that ended well answers. `renumbered`, `notes_renumbered` and
/// `deduplicated` are there only when this sync changed such a number: what a
/// sync before it that did not finish has named is in the status.
fn answer(be: &mut Backend, synced: &Synced, tally: &Tally) -> Value {
    let state = &tally.renumbered.state;
    let mut result = json!({
        "connector": state.connector,
        "version": state.version.as_deref().map(crate::render::san),
        "pushed": synced.pushed,
        "attempts": synced.attempts,
        "snapshots_merged": tally.snapshots,
        "tasks_new": tally.tasks_new,
        "tasks_updated": tally.tasks_updated,
        "synced_at": state.synced_at,
    });
    tally.renumbered.news(be).put(&mut result);
    result
}

pub(crate) fn not_set_up() -> ApiError {
    ApiError::bad_request(
        "sync is not set up: run `tasqx sync setup` to choose a OneDrive, Dropbox or iCloud \
         Drive folder, another folder or an R2 bucket",
    )
}

/// `tasqx sync --status`.
pub(crate) fn status(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    let store = store_path(be)?;
    let state = read_state(&state_path(&store))?;
    let encrypted = state.is_some() && read_key(&key_path(&store))?.is_some();
    let mut result = json!({
        "set_up": state.is_some(),
        "encrypted": encrypted,
        "connector": state.as_ref().map(|s| s.connector.clone()),
        "version": state
            .as_ref()
            .and_then(|s| s.version.as_deref())
            .map(crate::render::san),
        "synced_at": state.as_ref().and_then(|s| s.synced_at.clone()),
        "automatic": automatic::standing(be, &store),
    });
    if let Some(last) = state.as_ref().and_then(|s| s.renumbered.as_ref()) {
        last.tell(be, &mut result);
    }
    let now = crate::clock::now();
    let text = crate::render::sync_status(ctx, &result, now)
        + &crate::render::sync_automatic(ctx, &result, now);
    Ok((result, text))
}
