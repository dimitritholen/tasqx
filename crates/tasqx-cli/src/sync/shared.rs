//! The folder `remotes/<name>` that every store in one directory shared up to
//! 0.19.0 (D374). A store that was set up then goes on with the settings in it,
//! where they are: nothing is copied, so a connector finds all that it kept, and
//! nothing can stop halfway. No setup writes there any more.
//!
//! It holds the settings of one setup, which need not be that of the store that
//! asks. So each sync first looks whether they are surely its own, and stops for
//! a person when nobody can tell.

use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use super::automatic::mark;
use super::connection::{Connection, Place};
use super::kept_in::KeptIn;
use super::own;
use super::setup_id::{self, setup_id};
use super::state::{files_beside, read_state, state_path, write_state, State};

/// Refused, with `refused` for what was not done, unless the settings that
/// `state` leads to are surely those of `store`. The connector's lock is held.
pub(super) fn check(store: &Path, state: &State, refused: &str) -> Result<(), ApiError> {
    if are_ours(store, state)? {
        return Ok(());
    }
    if state.kept_in == KeptIn::Own {
        return Err(own::refusal(store, state, refused)?);
    }
    let State { connector, .. } = state;
    let dir = KeptIn::Shared.dir(store, connector)?;
    let address = match connector == super::asking::R2 {
        true => {
            " It looks the same when TASQX_R2_ENDPOINT is not what it was at the last sync: then \
             set it as it was."
        }
        false => "",
    };
    Err(ApiError::bad_request(format!(
        "sync: tasqx cannot tell whether the `{connector}` settings in {} are those of this \
         store, so {refused}. An older tasqx kept them there for every task file in this folder \
         together, and the setup of another one may have replaced them. Run `tasqx sync setup` \
         and choose the place of this store again. It then has settings of its own, and the other \
         task files stay as they are.{}{address}",
        crate::render::san(&dir.display().to_string()),
        in_the_way(store, state)?
    )))
}

/// The state files that speak against `state`, in words. One can be a copy that
/// somebody made, or not of tasqx, and nobody would look for that.
fn in_the_way(store: &Path, state: &State) -> Result<String, ApiError> {
    let mut others = others(store, &state.connector)?;
    if state.settings.is_some() {
        others.retain(|other| other.marked == Marked::No);
    }
    let names = others.iter().filter_map(|other| other.path.file_name());
    let names: Vec<_> = names.map(|name| format!("`{}`", name.display())).collect();
    if names.is_empty() {
        return Ok(String::new());
    }
    Ok(crate::render::san(&format!(
        " These files say that another store may use the settings, or tasqx cannot read them: {}.",
        names.join(", ")
    )))
}

/// Whether the settings that `state` leads to are surely those of `store`.
pub(super) fn are_ours(store: &Path, state: &State) -> Result<bool, ApiError> {
    if state.kept_in == KeptIn::Own {
        return own::is_of_its_setup(store, state);
    }
    let dir = state.dir(store)?;
    let others = others(store, &state.connector)?;
    let place_is_known = Connection::saved(&dir, &state.connector).place != Place::Unknown;
    if state.settings.is_some() {
        // The mark of an unknown place is the id of a setup, which a tasqx from
        // before the marks does not renew.
        return Ok(state.settings == mark(&dir, &state.connector)?
            && (place_is_known || others.iter().all(|other| other.marked == Marked::Yes)));
    }
    // No sync wrote down where it went, so nobody else may ever have been here.
    Ok(others.is_empty()
        && setup_id(&dir)?.is_none()
        && !(place_is_known && are_newer_than_the_state(store, &dir)))
}

/// `state` is about to go from beside `store`, or to lead to a folder of its
/// own, and that takes away what says that a store was here. The id of a setup
/// stays for whoever shares the settings now, or is moved in later. One that is
/// there does that too, except beside a store without a mark: it need not be of
/// the settings that this one had.
///
/// The setup after this can fail, and then the id is in the way of this store
/// itself. So when the settings are surely its own, its state says so: before
/// the id is there, unless the mark of an unknown place needs that.
pub(crate) fn leave(store: &Path, state: &State) -> Result<(), ApiError> {
    if state.kept_in == KeptIn::Own {
        return Ok(());
    }
    let dir = state.dir(store)?;
    if state.settings.is_some() && setup_id(&dir)?.is_some() {
        return Ok(());
    }
    if state.settings.is_some() || !are_ours(store, state)? {
        return setup_id::renew(&dir);
    }
    let write_down = |settings: Option<String>| {
        let state = State {
            settings,
            ..state.clone()
        };
        write_state(&state_path(store), &state)
    };
    let place = mark(&dir, &state.connector)?;
    if place.is_some() {
        write_down(place)?;
        return setup_id::renew(&dir);
    }
    setup_id::renew(&dir)?;
    write_down(mark(&dir, &state.connector)?)
}

/// Whether a store wrote down where it syncs (D366).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marked {
    Yes,
    No,
}

/// The state file of another store in the shared folder.
struct Other {
    path: PathBuf,
    marked: Marked,
}

/// The other stores in the directory of `store` whose settings of `connector`
/// are in the shared folder. A state that cannot be read may be of one.
fn others(store: &Path, connector: &str) -> Result<Vec<Other>, ApiError> {
    let own = state_path(store).canonicalize().ok();
    let mut others = Vec::new();
    for path in files_beside(store, ".sync.json")? {
        if own.is_some() && path.canonicalize().ok() == own {
            continue;
        }
        let marked = match read_state(&path) {
            Ok(Some(state)) if state.kept_in == KeptIn::Shared && state.connector == connector => {
                match state.settings {
                    Some(_) => Marked::Yes,
                    None => Marked::No,
                }
            }
            Ok(_) => continue,
            Err(_) => Marked::No,
        };
        others.push(Other { path, marked });
    }
    Ok(others)
}

/// Whether the settings were written after the last setup or sync of `store`
/// wrote its state. Each of those writes the settings first, so then somebody
/// else did, who can be gone since: a store that was disconnected leaves nothing.
fn are_newer_than_the_state(store: &Path, dir: &Path) -> bool {
    let written = |path: PathBuf| std::fs::metadata(path).and_then(|file| file.modified());
    match (written(dir.join("config.json")), written(state_path(store))) {
        (Ok(settings), Ok(state)) => settings > state,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
