//! Looking at a folder on behalf of the person who chose it: whether it can
//! hold the copy, and what it holds already.

use std::path::Path;
use std::time::Duration;

use tasqx_core::ApiError;

use super::copy_folder::{make_writable, settle, Held, Made, Patience, Stopped, Waiting};
use super::guided::Dialogue;

/// The person who chose the folder can stop the wait for it.
impl Waiting for Dialogue<'_> {
    fn begun(&mut self) {
        self.note("Waiting for the files in this folder to download, for a minute at most.");
    }

    fn until(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError> {
        self.person.until(done)
    }
}

/// See that `folder` can hold the copy, and make it: its path as the connector
/// takes it. Why not, when it cannot.
pub(super) fn prepare(dialogue: &mut Dialogue, folder: &Path) -> Result<(String, Made), Stopped> {
    let path = folder
        .to_str()
        .ok_or_else(|| format!("{} is not a name in UTF-8.", folder.display()))?;
    let refused = match held(dialogue, folder)? {
        Held::Nothing | Held::Copy => return Ok((path.to_string(), make_writable(folder)?)),
        Held::Arriving(why) => not_here(folder, &why),
        Held::Other => format!(
            "{} holds other files. Choose a folder that tasqx can have for itself.",
            folder.display()
        ),
    };
    Err(Stopped::Refused(refused))
}

pub(super) fn held(dialogue: &mut Dialogue, folder: &Path) -> Result<Held, Stopped> {
    settle(folder, Patience::DEFAULT, dialogue)
}

pub(super) fn not_here(folder: &Path, why: &str) -> String {
    format!(
        "{} holds a tasqx copy that is not completely on this computer yet: {why}. Nothing was \
         changed. See that your cloud app runs and is signed in, let it finish, and try again. If \
         it has finished and this stays, empty the folder and run `tasqx sync` on the computers \
         that are set up already: each has its own complete copy of the tasks.",
        folder.display()
    )
}
