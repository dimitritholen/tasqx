//! HEAD, the file that names the remote's version, and telling a remote nobody
//! has pushed to from one whose HEAD the sync client has not delivered yet.

use std::path::Path;

use super::is_hash;

/// Files that are there only once a push has landed, so a folder that holds
/// one and no HEAD is a copy still arriving. `history` is written after HEAD.
/// The others are the placeholders that iCloud Drive before macOS 14 puts in
/// the place of a file it has not downloaded, under another name; every other
/// client keeps the name, and reading the file downloads it.
///
/// A blob alone is no such sign: a first push that was killed leaves one, and
/// taking it for one would refuse every later push.
const PUSHED_BEFORE: [&str; 3] = ["history", ".HEAD.icloud", ".history.icloud"];

/// The version HEAD names, `None` for a remote nobody has pushed to.
pub(super) fn read_head(root: &Path) -> Result<Option<String>, String> {
    let file = root.join("HEAD");
    match std::fs::read_to_string(&file) {
        Ok(text) => {
            let hash = text.trim();
            if is_hash(hash) {
                Ok(Some(hash.to_string()))
            } else {
                Err(format!(
                    "{} does not hold a snapshot hash; is this folder a tasqx remote?",
                    file.display()
                ))
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let sign = PUSHED_BEFORE
                .iter()
                .find(|name| root.join(name).symlink_metadata().is_ok());
            match sign {
                None => Ok(None),
                Some(sign) => Err(format!(
                    "remote not fully synced yet: {} holds {sign} but no HEAD; try again once \
                     the folder has finished syncing",
                    root.display()
                )),
            }
        }
        Err(e) => Err(format!("cannot read HEAD in {}: {e}", root.display())),
    }
}

pub(super) fn not_synced(file: &str, hash: &str, what: &str) -> String {
    format!(
        "remote not fully synced yet: {file} names snapshot {hash}, which {what}; \
         try again once the folder has finished syncing"
    )
}
