//! Looking at a folder on behalf of the person who chose it: whether it can
//! hold the copy, and what it holds already.

use std::path::Path;
use std::time::Duration;

use tasqx_core::ApiError;

use super::copy_folder::{make_writable, settle, Held, Made, Patience, Stopped, Waiting};
use super::guided::Dialogue;

impl Dialogue<'_> {
    /// Wait as [`Person::until`](super::person::Person::until) does.
    pub(super) fn wait(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError> {
        self.person.until(done)
    }
}

/// The person who chose the folder can stop the wait for it.
impl Waiting for Dialogue<'_> {
    fn begun(&mut self) {
        self.note("Waiting for the files in this folder to download, for a minute at most.");
    }

    fn until(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError> {
        self.wait(done)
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
        Held::Taken(file) => taken(&file),
        Held::Other => format!(
            "{} holds other files. Choose a folder that tasqx can have for itself.",
            folder.display()
        ),
    };
    Err(Stopped::Refused(refused))
}

fn held(dialogue: &mut Dialogue, folder: &Path) -> Result<Held, Stopped> {
    settle(folder, Patience::DEFAULT, dialogue)
}

/// Whether `folder` holds a copy that is all here. An error for one that is not,
/// and for a file that the first push would write over. What else is wrong with
/// a folder is the connector's to say.
pub(super) fn has_a_copy(dialogue: &mut Dialogue, folder: &Path) -> Result<bool, ApiError> {
    match held(dialogue, folder) {
        Ok(Held::Copy) => Ok(true),
        Ok(Held::Arriving(why)) => Err(ApiError::bad_request(not_here(folder, &why))),
        Ok(Held::Taken(file)) => Err(ApiError::bad_request(taken(&file))),
        Err(Stopped::Cancelled(e)) => Err(e),
        _ => Ok(false),
    }
}

/// A copy that is not all here. The way out deletes nothing: not every computer
/// has every task, and this may be the last copy of some.
pub(super) fn not_here(folder: &Path, why: &str) -> String {
    format!(
        "{} holds a tasqx copy that is not completely on this computer yet: {why}. Nothing was \
         changed. See that your cloud app runs and is signed in, let it finish, and try again. If \
         that does not help, keep this folder as it is, and run `tasqx sync` on the computer with \
         the newest tasks. If that does not help either, set sync up in a new folder, and keep \
         this one until every computer is in order.",
        folder.display()
    )
}

/// The first push would write over `file`.
pub(super) fn taken(file: &Path) -> String {
    format!(
        "{} is not a file of tasqx, which keeps a file of its own under that name. Move it to \
         another folder, or choose another folder for the copy.",
        file.display()
    )
}
