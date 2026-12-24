//! Taking the connection of a store away, for `config edit` and for a setup that
//! the daemon runs (D381).

use std::path::Path;

use tasqx_core::ApiError;

use super::lock::SyncLock;
use super::state::{key_path, read_state, state_path};
use super::{automatic, io_error, shared};

/// Remove `<store>.sync.json` and `<store>.sync.key`. The remote itself is never
/// touched: no connector is even resolved.
///
/// It holds the store's [`SyncLock`], and the connector's when stores share its
/// settings, so it waits up to `lock::WAIT` for a sync or a setup to end and is
/// refused after that (D337): removed while a sync ran, the state file came back
/// when it ended. A setup left halfway is put back first.
///
/// `may` runs once the locks are held and before the first change. Nothing is
/// removed when it refuses.
///
/// The passphrase goes first and a failure stops it there, so the record that
/// names the connection is the last thing left: what was not finished is still
/// shown as a connection, and another disconnect finishes it.
pub(crate) fn disconnect(
    store: &Path,
    may: &dyn Fn() -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    const REFUSED: &str = "nothing was disconnected";
    let _store_lock = SyncLock::store(store, REFUSED)?;
    // A state that cannot be read names no connector, and is removed all the
    // same (D323).
    let state = read_state(&state_path(store)).ok().flatten();
    let _shared_lock = match &state {
        Some(state) => SyncLock::shared(store, state, REFUSED)?,
        None => None,
    };
    may()?;
    if let Some(state) = &state {
        shared::leave(store, state)?;
    }
    for path in [key_path(store), state_path(store)] {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(io_error(format!("cannot remove {}", path.display()))(e))
            }
            _ => {}
        }
    }
    automatic::forget(store);
    Ok(())
}
