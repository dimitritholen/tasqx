//! HEAD, the file that names the remote's version, and telling a remote nobody
//! has pushed to from one whose HEAD is not there.

use std::path::Path;

use super::copies::{conflict_copies, read_copy};
use super::is_hash;

/// What iCloud Drive before macOS 14 puts in the place of a file it has not
/// downloaded, under another name. Every other client keeps the name, and
/// reading the file downloads it.
const PLACEHOLDERS: [&str; 2] = [".HEAD.icloud", ".history.icloud"];

/// The version the remote is at.
pub(super) enum Version {
    /// Nobody has pushed.
    None,
    Head(String),
    /// HEAD is gone, and these conflict copies of it can be read. The remote
    /// is at each of them: a push that merged one writes HEAD again, and the
    /// others stay for the next pull.
    Copies(Vec<String>),
}

impl Version {
    /// Whether a push that expects `expected` has merged what is here.
    pub(super) fn is(&self, expected: Option<&str>) -> bool {
        match self {
            Version::None => expected.is_none(),
            Version::Head(head) => expected == Some(head),
            Version::Copies(copies) => expected.is_some_and(|e| copies.iter().any(|c| c == e)),
        }
    }
}

pub(super) fn read_version(root: &Path) -> Result<Version, String> {
    let file = root.join("HEAD");
    match std::fs::read_to_string(&file) {
        Ok(text) => {
            let hash = text.trim();
            if is_hash(hash) {
                Ok(Version::Head(hash.to_string()))
            } else {
                Err(format!(
                    "{} does not hold a snapshot hash; is this folder a tasqx remote?",
                    file.display()
                ))
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => without_head(root),
        Err(e) => Err(format!("cannot read HEAD in {}: {e}", root.display())),
    }
}

/// The version of a remote with no HEAD: the conflict copies of it that can be
/// read, or none when nothing shows that there was one. A placeholder says that
/// HEAD is on its way, so then nothing stands in for it.
///
/// A blob alone is no sign: a first push that was killed leaves one, and
/// taking it for one would refuse every later push.
fn without_head(root: &Path) -> Result<Version, String> {
    let is_there = |name: &str| root.join(name).symlink_metadata().is_ok();
    if let Some(sign) = PLACEHOLDERS.into_iter().find(|name| is_there(name)) {
        return Err(gone(root, sign));
    }
    let names = conflict_copies(root)?;
    let copies: Vec<String> = names
        .iter()
        .filter_map(|name| read_copy(root, name).ok())
        .collect();
    if !copies.is_empty() {
        return Ok(Version::Copies(copies));
    }
    let arriving = |name: &&String| read_copy(root, name).is_err_and(|no| no.unsure);
    // `history` is written after HEAD.
    match names.iter().find(arriving).map(String::as_str) {
        Some(sign) => Err(gone(root, sign)),
        None if shows_a_push(&root.join("history")) => Err(gone(root, "history")),
        None => Ok(Version::None),
    }
}

/// Whether `history` holds a version. A file of that name without one is
/// somebody else's; one that cannot be read may be ours.
fn shows_a_push(history: &Path) -> bool {
    match std::fs::read(history) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).lines().any(is_hash),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

fn gone(root: &Path, sign: &str) -> String {
    format!(
        "remote not fully synced yet: {} holds {sign} but no HEAD that can be read; try again \
         once the folder has finished syncing. If it has finished and HEAD stays away, put it \
         back from the deleted files of your cloud app. If that cannot be done, empty the folder \
         and run `tasqx sync` on every computer, each of which has its own complete copy of the \
         tasks",
        root.display()
    )
}

pub(super) fn not_synced(file: &str, hash: &str, what: &str) -> String {
    format!(
        "remote not fully synced yet: {file} names snapshot {hash}, which {what}; \
         try again once the folder has finished syncing"
    )
}
