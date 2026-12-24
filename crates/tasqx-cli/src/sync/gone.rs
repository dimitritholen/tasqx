//! A store whose connector has no settings at the place that its state names:
//! the task file was renamed or moved without them (D374). The connector would
//! only say that nobody configured it, in words of the protocol (D198).

use std::path::Path;

use tasqx_core::ApiError;

use super::asking::{DIR, R2};
use super::kept_in::KeptIn;
use super::setup_id::setup_id;
use super::state::{beside, State};

/// Refused, with `refused` for what was not done, when the settings that `state`
/// leads to are not there. It runs before the connector does, for which their
/// folder is made.
pub(super) fn check(store: &Path, state: &State, refused: &str) -> Result<(), ApiError> {
    let dir = state.dir(store)?;
    if !are_gone(state, &dir)? {
        return Ok(());
    }
    let State { connector, .. } = state;
    let folder = beside(store, ".sync.remotes");
    let advice = match state.kept_in {
        KeptIn::Own => format!(
            "They are in a folder with the name of the task file and `.sync.remotes` after it. If \
             you renamed or moved the task file, take that folder along, as {}. Or run `tasqx \
             sync setup` and choose the place of this store again",
            crate::render::san(&folder.display().to_string())
        ),
        // The folder it had can hold the settings of another store by now.
        KeptIn::Shared => "Did you rename or move the task file? Run `tasqx sync setup` and \
                           choose the place of this store again"
            .to_string(),
    };
    Err(ApiError::bad_request(format!(
        "sync: the `{connector}` settings of this store are not in {}, so {refused}. {advice}",
        crate::render::san(&dir.display().to_string())
    )))
}

/// Nobody knows which files another connector keeps, if any. But each setup of
/// this version writes its id, and each older one made the folder.
fn are_gone(state: &State, dir: &Path) -> Result<bool, ApiError> {
    let is_not_there = |path: &Path| matches!(path.try_exists(), Ok(false));
    Ok(match (state.connector.as_str(), state.kept_in) {
        (DIR | R2, _) => is_not_there(&dir.join("config.json")),
        (_, KeptIn::Own) => setup_id(dir)?.is_none(),
        (_, KeptIn::Shared) => is_not_there(dir),
    })
}
