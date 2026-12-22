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
//! version and time it left the remote at, and the tasks the last renumbering
//! gave another number ([`renumbered`]). Nothing about sync is in
//! `config.toml`, so two stores on one machine can sync to two remotes.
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
//! attempt ends with the remote holding this store.
//!
//! **The snapshot boundary.** A connector only ever holds ciphertext (D202).
//! `pull_snapshots` and `push_snapshot` in [`snapshots`] are the only two places
//! bytes cross between this store and the remote: the push seals the export with
//! the store's sync passphrase ([`seal`]) before the connector is handed the
//! file, and the pull opens every snapshot before any of them is merged —
//! one that is plaintext, altered, truncated or sealed under another
//! passphrase stops the sync with nothing from that pull merged. The opened
//! document is written to a file of its own in the attempt's private working
//! directory, since that file is what `store.import` reads. The passphrase is
//! `<store>.sync.key` beside the store, 0600, never in `<store>.sync.json`.

use std::path::Path;

use serde_json::{json, Value};
use tasqx_core::remote::{self, Limits};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::theme::Ctx;

mod answers;
mod connector;
mod journal;
mod lock;
mod prompt;
mod renumbered;
mod run_loop;
mod seal;
mod setup;
mod snapshots;
mod state;
#[cfg(test)]
mod tests;

pub(crate) use connector::{connector_at, describe, short_version};
pub(crate) use lock::SyncLock;
pub(crate) use setup::{apply_setup, setup};
pub(crate) use state::{key_path, read_key, read_state, state_path, store_path};

use renumbered::{after_failure, Renumbered};
use run_loop::{run_loop, Synced, Tally};
use seal::SyncKey;
use state::{write_state, State};

fn io_error(what: String) -> impl FnOnce(std::io::Error) -> ApiError {
    move |e| ApiError::internal(format!("sync: {what}: {e}"))
}

/// `tasqx sync`.
pub(crate) fn run(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    let store = store_path(be)?;
    let _lock = SyncLock::store(&store, "nothing was synced")?;
    let before = read_state(&state_path(&store))?.ok_or_else(not_set_up)?;
    let name = before.connector.clone();
    let _connector = SyncLock::connector(&store, &name, "nothing was synced")?;
    let Some(passphrase) = read_key(&key_path(&store))? else {
        return Err(ApiError::bad_request(format!(
            "sync: this store has no sync passphrase, so its snapshots cannot be encrypted \
             (it was set up before sync encrypted them): run `tasqx sync setup {name}` again \
             to set one"
        )));
    };
    let key = SyncKey::new(passphrase);
    let connector = connector_at(&store, &name)?.with_limits(Limits {
        timeout: remote::TRANSFER_TIMEOUT,
        ..Limits::default()
    });
    let mut tally = Tally::default();
    let ended = run_loop(be, &connector, &std::env::temp_dir(), &key, &mut tally);
    let result = record(&store, before, ended, tally)?;
    let text = crate::render::synced(ctx, &result);
    Ok((result, text))
}

/// Record in the store's state how a sync ended, and answer it. `before` is
/// the state it began with.
fn record(
    store: &Path,
    before: State,
    ended: Result<Synced, ApiError>,
    tally: Tally,
) -> Result<Value, ApiError> {
    let synced = match ended {
        Ok(synced) => synced,
        Err(e) => return Err(after_failure(store, before, tally.renumbered, e)),
    };
    let state = State {
        connector: before.connector,
        version: Some(synced.version.clone()),
        synced_at: Some(crate::clock::now().to_string()),
        renumbered: Renumbered::now(tally.renumbered.clone()).or(before.renumbered),
    };
    write_state(&state_path(store), &state)?;
    Ok(answer(&state, &synced, &tally))
}

/// What a sync that ended well answers. `renumbered` is there only when this
/// sync gave a task another number.
fn answer(state: &State, synced: &Synced, tally: &Tally) -> Value {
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
    if !tally.renumbered.is_empty() {
        result["renumbered"] = json!(tally.renumbered);
    }
    result
}

pub(crate) fn not_set_up() -> ApiError {
    ApiError::bad_request(
        "sync is not set up: run `tasqx sync setup <connector>` to choose a remote \
         (`tasqx sync setup dir` keeps it in a shared folder)",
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
    });
    let last = state.as_ref().and_then(|s| s.renumbered.as_ref());
    Renumbered::put(last, &mut result);
    let text = crate::render::sync_status(ctx, &result, crate::clock::now());
    Ok((result, text))
}
