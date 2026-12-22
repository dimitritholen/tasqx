//! The second copies of HEAD that a sync client makes when two machines wrote
//! it while apart (D200), and what any file in the folder still needs.
//!
//! What counts as a conflict copy is merged and later deleted, so that test is
//! narrow. What keeps a snapshot from being pruned is wide: a file that only
//! might name one is enough.

use std::path::Path;

use super::is_hash;

/// HEAD is a hash and a line break. A longer file is something else, and is
/// not read: that would download one that is only online.
const LONGEST_POINTER: u64 = 128;

/// What a file names, read as HEAD is.
pub(super) enum Pointer {
    To(String),
    /// It cannot be read now, or is only the start of one: why.
    Arriving(String),
    /// The file is something else.
    No,
}

pub(super) fn read_pointer(file: &Path) -> Pointer {
    let read = || {
        if std::fs::metadata(file)?.len() > LONGEST_POINTER {
            return Ok(None);
        }
        std::fs::read(file).map(Some)
    };
    let bytes = match read() {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Pointer::No,
        Err(e) => return Pointer::Arriving(format!("cannot be read: {e}")),
    };
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim();
    if is_hash(text) {
        Pointer::To(text.to_string())
    } else if text.len() < 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        // Also an empty file, which is how some clients begin a download.
        Pointer::Arriving("is cut off".into())
    } else {
        Pointer::No
    }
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
/// too, so what it holds has to tell.
fn is_named_for_a_computer(name: &str) -> bool {
    name.strip_prefix("HEAD-").is_some_and(|computer| {
        computer.starts_with(char::is_alphanumeric)
            && computer.chars().count() <= 63
            && computer
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    })
}

fn names_in(root: &Path) -> Result<Vec<String>, String> {
    let unlisted = |e| format!("cannot list {}: {e}", root.display());
    let mut names = Vec::new();
    for entry in std::fs::read_dir(root).map_err(unlisted)? {
        // A name that is not Unicode cannot be opened by what it is turned into, so
        // the file counts as one that cannot be read.
        let name = entry.map_err(unlisted)?.file_name();
        names.push(name.to_string_lossy().into_owned());
    }
    // Every pull lists them in one order.
    names.sort();
    Ok(names)
}

/// The conflict copies of HEAD in `root`, by file name, and what each names.
pub(super) fn conflict_copies(root: &Path) -> Result<Vec<(String, Pointer)>, String> {
    let mut copies = Vec::new();
    for name in names_in(root)? {
        let onedrive = is_named_for_a_computer(&name);
        if !onedrive && !is_conflict_copy(&name) {
            continue;
        }
        let pointer = read_pointer(&root.join(&name));
        if !(onedrive && matches!(pointer, Pointer::No)) {
            copies.push((name, pointer));
        }
    }
    Ok(copies)
}

/// Remove the conflict copies whose hash is in `merged`. Runs under the lock,
/// after HEAD has moved; a copy that cannot be read or removed is left.
pub(super) fn supersede(root: &Path, merged: &[String]) -> Result<(), String> {
    for (name, pointer) in conflict_copies(root)? {
        if matches!(pointer, Pointer::To(hash) if merged.contains(&hash)) {
            let _ = std::fs::remove_file(root.join(&name));
        }
    }
    Ok(())
}

/// Every hash that a file beside HEAD holds, whatever the file is called. An
/// error when one that may be a copy of HEAD cannot be read: what it names is
/// unknown, so nothing is known to be unneeded.
pub(super) fn named_by_others(root: &Path) -> Result<Vec<String>, String> {
    let mut named = Vec::new();
    for name in names_in(root)? {
        let file = root.join(&name);
        if ["HEAD", "history", "lock"].contains(&name.as_str()) || file.is_dir() {
            continue;
        }
        let may_be_a_copy = match read_pointer(&file) {
            Pointer::To(hash) => {
                named.push(hash);
                false
            }
            Pointer::Arriving(_) => name.starts_with("HEAD"),
            Pointer::No => is_conflict_copy(&name),
        };
        // iCloud's placeholder for a file that is not downloaded.
        if may_be_a_copy || (name.starts_with(".HEAD") && name.ends_with(".icloud")) {
            return Err(format!(
                "conflict copy {name:?} cannot be read, so nothing is pruned"
            ));
        }
    }
    Ok(named)
}
