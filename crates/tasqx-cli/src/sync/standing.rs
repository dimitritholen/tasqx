//! How the sync of a store stands, for `tasqx sync --status` and `sync.status`
//! (D379). It reads the files beside the store, and asks no connector.

use std::borrow::BorrowMut;
use std::ffi::OsStr;
use std::path::Path;

use serde_json::{json, Value};
use tasqx_core::error::ErrorBody;
use tasqx_core::ApiError;

use super::connection::{Connection, Place};
use super::state::{journal_path, key_path, read_key, read_state, state_path, store_path, State};
use super::{automatic, connector, gone, key_of, shared, REFUSED};
use crate::backend::Backend;
use crate::theme::Ctx;

/// `tasqx sync --status`.
pub(crate) fn status(be: &mut Backend, ctx: &Ctx) -> crate::CmdOutcome {
    let store = store_path(be)?;
    // Only a daemon syncs by itself, and this is the one that answered.
    let daemon = be.remote_socket().is_some();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let result = of(&store, daemon, &path, || Ok(be))?;
    let now = crate::clock::now();
    let text = crate::render::sync_status(ctx, &result, now)
        + &crate::render::sync_automatic(ctx, &result, now);
    Ok((result, text))
}

/// `daemon`: whether one has the store. `path`: the `PATH` where a sync finds its
/// connector. `be` gives the store itself, which is
/// needed only to name what a sync renumbered.
pub(super) fn of<B: BorrowMut<Backend>>(
    store: &Path,
    daemon: bool,
    path: &OsStr,
    be: impl FnOnce() -> Result<B, ApiError>,
) -> Result<Value, ApiError> {
    let state = read_state(&state_path(store))?;
    let state = state.as_ref();
    let mut result = json!({
        "set_up": state.is_some(),
        "encrypted": state.is_some() && read_key(&key_path(store))?.is_some(),
        "connector": state.map(|s| s.connector.clone()),
        "place": state.and_then(|s| place(store, s)),
        "version": state.and_then(|s| s.version.as_deref()).map(crate::render::san),
        "synced_at": state.and_then(|s| s.synced_at.clone()),
        "problem": state.and_then(|s| problem(store, s, path)).map(|e| ErrorBody::from(&e)),
        "automatic": automatic::standing(store, daemon),
    });
    if let Some(last) = state.and_then(|s| s.renumbered.as_ref()) {
        last.tell(be()?.borrow_mut(), &mut result);
    }
    Ok(result)
}

/// Where the copy is, `None` when only the connector knows or the settings may
/// be another store's (D374).
fn place(store: &Path, state: &State) -> Option<Value> {
    match Connection::with_state(store, state).ok()?.place {
        Place::Folder(path) => Some(json!({
            "kind": "folder",
            "path": crate::render::san(&path.display().to_string()),
        })),
        Place::Bucket {
            bucket, object_key, ..
        } => Some(json!({
            "kind": "bucket",
            "bucket": crate::render::san(&bucket),
            "object_key": crate::render::san(&object_key),
        })),
        Place::Unknown => None,
    }
}

/// Why each sync would stop before it asks the connector anything, in the words
/// of that sync. During a setup nobody can say.
fn problem(store: &Path, state: &State, path: &OsStr) -> Option<ApiError> {
    if journal_path(store).exists() {
        return None;
    }
    let check = gone::check(store, state, REFUSED)
        .and_then(|()| shared::check(store, state, REFUSED))
        .and_then(|()| key_of(store, &state.connector))
        .and_then(|_| connector::is_there(&state.connector, path));
    check.err()
}
