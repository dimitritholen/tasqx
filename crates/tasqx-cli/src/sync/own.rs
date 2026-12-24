//! Whether the folder `<store>.sync.remotes/<name>` is that of the setup that the
//! store's state is from (D374). It has the name of the task file and stays when
//! that is removed, renamed or no longer syncs, so the next one with that name
//! finds it. Each setup writes the same new id in the state and beside the
//! folder, and no two setups have one.

use std::path::Path;

use tasqx_core::ApiError;

use super::setup_id::setup_id;
use super::state::{beside, State};

/// `state` is of a store with a folder of its own.
pub(super) fn is_of_its_setup(store: &Path, state: &State) -> Result<bool, ApiError> {
    Ok(state.setup.is_some() && state.setup == setup_id(&state.dir(store)?)?)
}

/// Why nothing goes on with a folder that is not, with `refused` for what was
/// not done.
pub(super) fn refusal(store: &Path, state: &State, refused: &str) -> Result<ApiError, ApiError> {
    let shown = |path: &Path| crate::render::san(&path.display().to_string());
    Ok(ApiError::bad_request(format!(
        "sync: the `{}` settings in {} are from another task file, or from an earlier setup of \
         this one, so {refused}. Did you rename or move this task file? Then put its own folder \
         there, as {}, and first take away the one that is there now. Or run `tasqx sync setup` \
         and choose the place of this store again",
        state.connector,
        shown(&state.dir(store)?),
        shown(&beside(store, ".sync.remotes")),
    )))
}
