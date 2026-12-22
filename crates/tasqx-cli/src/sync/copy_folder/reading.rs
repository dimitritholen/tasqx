//! What a folder holds at this moment, by the rules of `tasqx-remote-dir`: a
//! table that the tests of both read keeps them in step.

use std::path::Path;

use super::{is_part_of_a_copy, names_in, Held, ReadFile};

/// What `root` holds now.
pub(super) fn look(root: &Path, read: ReadFile) -> Result<Held, String> {
    let names = names_in(root)?;
    let has = |name: &str| names.iter().any(|n| n == name);
    let is_whole = |version: &str| {
        let snapshot = root.join("snapshots").join(version).metadata();
        snapshot.is_ok_and(|m| m.is_file() && m.len() > 0)
    };
    let absent = |file: &str| format!("the snapshot that its file {file} names is not there");
    if has("HEAD") {
        return Ok(match read_pointer(root, "HEAD", read) {
            Pointer::To(version) if is_whole(&version) => Held::Copy,
            Pointer::To(_) => Held::Arriving(absent("HEAD")),
            Pointer::Arriving(why) => Held::Arriving(why),
            Pointer::No => Held::Other,
        });
    }
    if has("history") && is_foreign(root, read) {
        return Ok(Held::Taken(root.join("history")));
    }
    let mut missing = names.iter().any(|n| is_part_of_a_copy(n) || n == "history");
    let mut why = "its file HEAD is not there".to_string();
    // A second copy of HEAD stands in for one that is gone, but not for one
    // that is on its way.
    let seconds = names.iter().filter(|n| is_second_head(n));
    for name in seconds.filter(|_| !has(".HEAD.icloud")) {
        why = match read_pointer(root, name, read) {
            Pointer::To(version) if is_whole(&version) => return Ok(Held::Copy),
            Pointer::To(_) => absent(name),
            Pointer::Arriving(why) => why,
            Pointer::No => continue,
        };
        missing = true;
    }
    Ok(match missing {
        true => Held::Arriving(why),
        false if names.is_empty() => Held::Nothing,
        false => Held::Other,
    })
}

/// What a file names, read as HEAD is.
enum Pointer {
    To(String),
    /// It cannot be read now, or is only the start of one: why.
    Arriving(String),
    /// The file is something else.
    No,
}

fn read_pointer(root: &Path, name: &str, read: ReadFile) -> Pointer {
    let bytes = match read(&root.join(name)) {
        Ok(bytes) => bytes,
        Err(e) => return Pointer::Arriving(format!("its file {name} cannot be read: {e}")),
    };
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim();
    if is_version(text) {
        Pointer::To(text.to_string())
    } else if text.len() < 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        // Also an empty file, which is how some clients begin a download.
        Pointer::Arriving(format!("its file {name} is cut off"))
    } else {
        Pointer::No
    }
}

/// Whether the file `history` is not the one that tasqx writes.
fn is_foreign(root: &Path, read: ReadFile) -> bool {
    let versions = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).lines().any(is_version);
    matches!(read_pointer(root, "history", read), Pointer::No)
        && !read(&root.join("history")).is_ok_and(versions)
}

/// Whether `text` is a version: a SHA-256 in lowercase hex.
fn is_version(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `name` is one that a cloud client gives a second copy of HEAD. What
/// it holds has to tell: such a name can be anybody's.
fn is_second_head(name: &str) -> bool {
    let named_for_a_computer = |rest: &str| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    let numbered = |rest: &str| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    name.starts_with("HEAD.sync-conflict-")
        || (name.starts_with("HEAD (") && name.contains("conflicted copy "))
        || name.strip_prefix("HEAD ").is_some_and(numbered)
        || name.strip_prefix("HEAD-").is_some_and(named_for_a_computer)
}
