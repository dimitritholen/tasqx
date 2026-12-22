//! The second copies of HEAD that a sync client makes when two machines wrote
//! it while apart (D200), and what any file in the folder still needs.
//!
//! What counts as a conflict copy is merged and later deleted, so that test is
//! narrow. What keeps a snapshot from being pruned is wide: a file that only
//! might name one is enough.

use std::ffi::OsStr;
use std::path::Path;

use super::is_hash;

/// HEAD is a hash and a line break. A longer file is something else, and is
/// not read: that would download one that is only online.
const LONGEST_POINTER: u64 = 128;

/// Why a file is not a pointer.
pub(super) struct NoPointer {
    why: String,
    /// It may become one: it cannot be read now, or is only the start of one.
    pub(super) unsure: bool,
}

impl std::fmt::Display for NoPointer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// The hash that the file `name` holds, as HEAD does.
pub(super) fn read_copy(root: &Path, name: impl AsRef<OsStr>) -> Result<String, NoPointer> {
    let unsure = |e: std::io::Error| NoPointer {
        why: e.to_string(),
        unsure: true,
    };
    let file = root.join(name.as_ref());
    let other = NoPointer {
        why: "it does not hold a snapshot hash".into(),
        unsure: false,
    };
    if std::fs::metadata(&file).map_err(unsure)?.len() > LONGEST_POINTER {
        return Err(other);
    }
    let bytes = std::fs::read(&file).map_err(unsure)?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim();
    if is_hash(text) {
        return Ok(text.to_string());
    }
    // Also an empty file, which is how some clients begin a download.
    let begun = text.len() < 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
    Err(NoPointer {
        unsure: begun,
        ..other
    })
}

/// Whether `name`, a file in the remote's root, is a sync client's conflict
/// copy of HEAD. Each client's own spelling and nothing near it, since what a
/// match names gets merged and later deleted. OneDrive's is
/// [`is_named_for_a_computer`].
fn is_conflict_copy(name: &str) -> bool {
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    // Dropbox: `HEAD (<device>'s conflicted copy <date>)`, with or without the
    // device, and with a number when that name was taken.
    if let Some(inner) = name
        .strip_prefix("HEAD (")
        .and_then(|r| r.strip_suffix(')'))
    {
        return inner.starts_with("conflicted copy ") || inner.contains("'s conflicted copy ");
    }
    // Syncthing: `<name>.sync-conflict-<yyyymmdd>-<hhmmss>-<short device id>`,
    // the extension (HEAD has none) after it. The device id may be empty.
    if let Some(rest) = name.strip_prefix("HEAD.sync-conflict-") {
        let mut parts = rest.splitn(3, '-');
        let (Some(date), Some(time), Some(device)) = (parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        return digits(date, 8)
            && digits(time, 6)
            && device.bytes().all(|b| b.is_ascii_alphanumeric());
    }
    // iCloud Drive: `HEAD 2`, `HEAD 3`, …
    if let Some(n) = name.strip_prefix("HEAD ") {
        return !n.is_empty()
            && !n.starts_with('0')
            && n.bytes().all(|b| b.is_ascii_digit())
            && n != "1";
    }
    false
}

/// OneDrive's spelling, `HEAD-<computer>`. A person can name a file like that
/// too, so it is a conflict copy only when it holds a pointer.
fn is_named_for_a_computer(name: &str) -> bool {
    name.strip_prefix("HEAD-").is_some_and(|computer| {
        computer.starts_with(char::is_alphanumeric)
            && computer.chars().count() <= 63
            && computer
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    })
}

/// The conflict copies of HEAD in `root`, by file name, sorted so every pull
/// lists them in one order.
pub(super) fn conflict_copies(root: &Path) -> Result<Vec<String>, String> {
    let entries =
        std::fs::read_dir(root).map_err(|e| format!("cannot list {}: {e}", root.display()))?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            is_conflict_copy(n) || (is_named_for_a_computer(n) && read_copy(root, n).is_ok())
        })
        .collect();
    names.sort();
    Ok(names)
}

/// Remove the conflict copies whose hash is in `merged`. Runs under the lock,
/// after HEAD has moved; a copy that cannot be read or removed is left.
pub(super) fn supersede(root: &Path, merged: &[String]) -> Result<(), String> {
    for name in conflict_copies(root)? {
        if read_copy(root, &name).is_ok_and(|h| merged.contains(&h)) {
            let _ = std::fs::remove_file(root.join(&name));
        }
    }
    Ok(())
}

/// Every hash that a file beside HEAD holds, whatever the file is called. An
/// error when one that may be a copy of HEAD cannot be read: what it names is
/// unknown, so nothing is known to be unneeded.
pub(super) fn named_by_others(root: &Path) -> Result<Vec<String>, String> {
    let unlisted = |e| format!("cannot list {}: {e}", root.display());
    let mut named = Vec::new();
    for entry in std::fs::read_dir(root).map_err(unlisted)? {
        let entry = entry.map_err(unlisted)?;
        let name = entry.file_name();
        if ["HEAD", "history", "lock"].iter().any(|own| name == *own) || entry.path().is_dir() {
            continue;
        }
        let spelled = name.to_string_lossy();
        match read_copy(root, &name) {
            Ok(hash) => named.push(hash),
            Err(no) if is_conflict_copy(&spelled) || (no.unsure && begins_like_head(&spelled)) => {
                return Err(format!(
                    "conflict copy {spelled:?} cannot be read ({no}), so nothing is pruned"
                ));
            }
            // iCloud's placeholder for a copy that is not downloaded.
            Err(_) if spelled.ends_with(".icloud") && begins_like_head(&spelled) => {
                return Err(format!(
                    "{spelled:?} is not downloaded, so nothing is pruned"
                ));
            }
            Err(_) => {}
        }
    }
    Ok(named)
}

fn begins_like_head(name: &str) -> bool {
    let name = name.strip_prefix('.').unwrap_or(name);
    name.get(..4)
        .is_some_and(|n| n.eq_ignore_ascii_case("HEAD"))
}
