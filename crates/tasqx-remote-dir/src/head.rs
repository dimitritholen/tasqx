//! HEAD, the file that names the remote's version, and telling a remote nobody
//! has pushed to from one whose HEAD is not there.

use std::path::Path;

use super::copies::{conflict_copies, read_pointer, Pointer};
use super::history;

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
    let head = root.join("HEAD");
    if !is_there(&head) {
        return without_head(root);
    }
    match read_pointer(&head) {
        Pointer::To(hash) => Ok(Version::Head(hash)),
        Pointer::Arriving(why) => Err(not_synced(root, &format!("its file HEAD {why}"))),
        Pointer::No => Err(format!(
            "{} does not hold a snapshot hash; is this folder a tasqx remote?",
            head.display()
        )),
    }
}

pub(super) fn is_there(file: &Path) -> bool {
    !matches!(file.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// The version of a remote with no HEAD: the conflict copies of it that can be
/// read, or none when nothing shows that there was one.
///
/// iCloud Drive before macOS 14 puts a placeholder, under another name, where a
/// file is that it has not downloaded. Every other client keeps the name, and
/// reading the file downloads it. One for HEAD says that it is on its way, so
/// then nothing stands in for it.
///
/// A blob alone is no sign: a first push that was killed leaves one, and
/// taking it for one would refuse every later push.
fn without_head(root: &Path) -> Result<Version, String> {
    let gone = |sign: &str| {
        let what = format!("it holds {sign} but no HEAD that can be read");
        Err(not_synced(root, &what))
    };
    // First of all, because every push writes that file.
    let pushed = history::is_ours(root)?;
    if is_there(&root.join(".HEAD.icloud")) {
        return gone(".HEAD.icloud");
    }
    let (mut copies, mut arriving) = (Vec::new(), None);
    for (name, pointer) in conflict_copies(root)? {
        match pointer {
            Pointer::To(hash) => copies.push(hash),
            Pointer::Arriving(_) => arriving = Some(name),
            Pointer::No => {}
        }
    }
    if !copies.is_empty() {
        return Ok(Version::Copies(copies));
    }
    match arriving {
        Some(name) => gone(&name),
        None if pushed => gone("history"),
        None if is_there(&root.join(".history.icloud")) => gone(".history.icloud"),
        None => Ok(Version::None),
    }
}

/// The refusal of a copy that is not all here. Its way out deletes nothing: not
/// every computer has every task, and this may be the last copy of some.
pub(super) fn not_synced(root: &Path, what: &str) -> String {
    format!(
        "remote not fully synced yet: {}: {what}. Let your cloud app finish, and try again. If \
         that does not help, keep this folder as it is, and run `tasqx sync` on the computer \
         with the newest tasks. If that does not help either, set sync up in a new folder, and \
         keep this one until every computer is in order",
        root.display()
    )
}
