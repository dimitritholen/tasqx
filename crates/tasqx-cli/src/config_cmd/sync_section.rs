//! The Sync section of the settings screen: what it shows, and connect, sync and
//! disconnect.

use serde_json::Value;
use tasqx_core::{remote, ApiError};

use crate::backend::Backend;
use crate::theme::{Caps, Ctx};
use crate::{render, sync, tui};

/// The Sync section as it stands on disk right now: the connector's name,
/// its last synced version (short) and how long ago that was, and whether a
/// passphrase is set up — the same three files `tasqx sync --status` reads
/// (`<store>.sync.json`, `<store>.sync.key`), through the same helpers.
///
/// `store_path` fails for a store the daemon cannot name a file for (an
/// in-memory store, or a pre-D74 daemon): there is no file to have set up, and
/// `c` says so when it is pressed. A file that is there and cannot be read is
/// reported as that, never as "not set up" (D323).
pub(super) fn sync_info(be: &mut Backend) -> tui::settings::SyncInfo {
    let Ok(store) = sync::store_path(be) else {
        return tui::settings::SyncInfo::default();
    };
    let key_file = std::fs::symlink_metadata(sync::key_path(&store)).is_ok();
    let without_state = |problem| tui::settings::SyncInfo {
        problem,
        key_file,
        ..Default::default()
    };
    let state = match sync::read_state(&sync::state_path(&store)) {
        Ok(Some(state)) => state,
        Ok(None) => return without_state(None),
        Err(e) => return without_state(Some(e.message)),
    };
    let (encrypted, problem) = match sync::read_key(&sync::key_path(&store)) {
        Ok(key) => (key.is_some(), None),
        Err(e) => (false, Some(e.message)),
    };
    let now = crate::clock::now();
    let synced_relative = state
        .synced_at
        .as_deref()
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map(|at| render::day_ago(at, now));
    tui::settings::SyncInfo {
        target: sync_target(&store, &state),
        connector: Some(state.connector),
        version: state.version.as_deref().map(sync::short_version),
        synced_relative,
        encrypted,
        problem,
        key_file,
    }
}

/// Where the connector keeps this store's snapshots, for the two whose
/// settings file tasqx knows: the folder of `dir`, the bucket and the object
/// key of `r2`. Read from the connector's `config.json`, which holds no secret,
/// and only these fields of it. The protocol (D198) has no verb that asks, so
/// any other connector's is `None`, as is a file that does not say, or that can
/// be another store's (D374).
fn sync_target(store: &std::path::Path, state: &sync::State) -> Option<String> {
    let read = || sync::settings_of(store, state).ok();
    let said = |config: &Value, key: &str| {
        let text = render::san(config.get(key)?.as_str()?);
        (!text.is_empty()).then_some(text)
    };
    match state.connector.as_str() {
        "dir" => said(&read()?, "path"),
        "r2" => {
            let config = read()?;
            Some(format!(
                "bucket {}, object key {}, account {}",
                said(&config, "bucket")?,
                said(&config, "object_key")?,
                said(&config, "account_id")?
            ))
        }
        _ => None,
    }
}

/// `c` (connect), once a name is chosen: the connector's own fields, the same
/// `describe` reply `tasqx sync setup` reads before it asks for them.
pub(super) fn describe_connector(
    be: &mut Backend,
    name: &str,
) -> Result<Vec<remote::Field>, ApiError> {
    let store = sync::store_path(be)?;
    let connector = sync::connector_at(&store, name)?;
    Ok(sync::describe(&connector)?.fields)
}

/// `s` (sync now): the first line `tasqx sync` prints, rendered without
/// color. The line lands in a ratatui span, which draws an SGR escape as
/// literal text (`[1msynced[0m`), so the terminal's caps must not reach it.
/// Then the words for each number the sync changed, all of them: the
/// screen scrolls. A sync that failed gives both as well, the first being what
/// went wrong.
pub(super) fn sync_now(be: &mut Backend, ctx: &Ctx) -> Result<SyncSaid, SyncSaid> {
    let plain = Ctx::new(ctx.theme.clone(), Caps::PLAIN).with_cols(ctx.cols);
    let first = |text: &str| text.lines().next().unwrap_or("synced").to_string();
    match sync::run(be, &plain) {
        Ok((result, text)) => Ok((first(&text), render::renumbered_words(&result))),
        Err(e) => {
            let moved = e.data.as_ref().map(render::renumbered_words);
            // The footer is one line, and an error can have a list in it.
            let message: Vec<&str> = e.message.lines().map(str::trim).collect();
            let message = message.join(" ");
            let said = match sync::store_path(be) {
                Ok(store) => why_first(&message, &sync::state_path(&store)),
                Err(_) => message,
            };
            Err((said, moved.unwrap_or_default()))
        }
    }
}

/// A failed sync's words for the footer, which cuts them in a small window:
/// when `state` could not be written, why comes before any path. The reason
/// is the system's own, and ends in its number.
pub(super) fn why_first(message: &str, state: &std::path::Path) -> String {
    let path = render::san(&state.to_string_lossy());
    let Some((_, why)) = message.split_once(&format!("cannot write {path}: ")) else {
        return message.to_string();
    };
    let number = why.find("(os error ").unwrap_or(why.len());
    let end = why[number..]
        .find(')')
        .map_or(why.len(), |i| number + i + 1);
    format!("cannot write the sync state: {}. {message}", &why[..end])
}

/// One line for the footer, and the words for each changed number.
type SyncSaid = (String, Vec<String>);

/// The form's submit: the SAME write `tasqx sync setup` performs
/// (`sync::apply_setup`), never a second implementation of it. Which fields are
/// `secret` comes with the form, as the connector described them when it was
/// filled in; it is not asked to describe itself again.
pub(super) fn submit_sync_setup(
    be: &mut Backend,
    name: &str,
    values: remote::Values,
    secret: &[String],
    passphrase: String,
) -> Result<tui::settings::SyncInfo, ApiError> {
    let store = sync::store_path(be)?;
    let connector = sync::connector_at(&store, name)?;
    sync::apply_setup(&store, name, &connector, secret, values, passphrase)?;
    Ok(sync_info(be))
}

/// `d` (disconnect), confirmed: remove `<store>.sync.json` and
/// `<store>.sync.key`. The remote itself is never touched — the confirm text
/// says so, and there is nothing here that could reach it: no connector is
/// even resolved.
///
/// It holds the store's `sync::SyncLock`, and the connector's when stores share
/// its settings, so it waits up to
/// `sync::lock::WAIT` for a sync or a setup to end and is refused after that
/// (D337): removed while a sync ran, the state file came back when it ended. A
/// setup left halfway is put back first.
///
/// The passphrase goes first and a failure stops it there, so the record that
/// names the connection is the last thing left: what was not finished is still
/// on the SYNC line, and `d` finishes it.
pub(super) fn disconnect_sync(be: &mut Backend) -> Result<(), ApiError> {
    let store = sync::store_path(be)?;
    const REFUSED: &str = "nothing was disconnected";
    let _store_lock = sync::SyncLock::store(&store, REFUSED)?;
    // A state that cannot be read names no connector, and is removed all the
    // same (D323).
    let state = sync::read_state(&sync::state_path(&store)).ok().flatten();
    let _shared_lock = match &state {
        Some(state) => sync::SyncLock::shared(&store, state, REFUSED)?,
        None => None,
    };
    if let Some(state) = &state {
        sync::leave_shared(&store, state)?;
    }
    for path in [sync::key_path(&store), sync::state_path(&store)] {
        if let Err(e) = std::fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(ApiError::internal(format!(
                    "sync: cannot remove {}: {e}",
                    path.display()
                )));
            }
        }
    }
    sync::forget_automatic(&store);
    Ok(())
}
