//! `history`, the versions HEAD has held, and deleting the snapshots that
//! nothing needs any more.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use super::copies::{named_by_others, read_pointer, Pointer};
use super::head::{is_there, Version};
use super::unnamed::Notes;
use super::{blob_path, is_hash, state_dir, write_atomic};

/// How many versions survive a push that merged them all: HEAD and the four
/// before it.
const KEEP: usize = 5;

/// Whether a folder without a HEAD has a `history` that tasqx wrote, all of it
/// or its start. An error when somebody else's file has that name, or may have:
/// a push would write over it.
pub(super) fn is_ours(root: &Path) -> Result<bool, String> {
    let file = root.join("history");
    if !is_there(&file) {
        return Ok(false);
    }
    let bytes = std::fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    if String::from_utf8_lossy(&bytes).lines().any(is_hash)
        || matches!(read_pointer(&file), Pointer::Arriving(_))
    {
        return Ok(true);
    }
    Err(format!(
        "{} is not a file of tasqx, which keeps a file of its own under that name; move it to \
         another folder, or set sync up in another folder",
        file.display()
    ))
}

/// After a push has moved HEAD from `before` to `head`, with the snapshots
/// `merged` in it: note it, and prune.
///
/// Without a HEAD before the push nothing is deleted, because what the other
/// snapshots are for is unknown: a cloud client can deliver one before the HEAD
/// that names it.
pub(super) fn tidy(
    root: &Path,
    head: &str,
    before: &Version,
    mut merged: Vec<String>,
) -> Result<(), String> {
    let kept = record(root, head)?;
    let state = state_dir()?;
    let mut notes = Notes::load(&state, root);
    if let Version::Head(before) = before {
        merged.push(before.clone());
    }
    for hash in &merged {
        notes.merged(hash);
    }
    let pruned = match before {
        Version::Head(_) => prune(root, kept, &mut notes),
        Version::None | Version::Copies(_) => Ok(()),
    };
    // Also when nothing could be pruned: what was merged is known only now.
    notes.save(&state)?;
    pruned
}

/// The day it is, counted from 1970.
fn today() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs() / (24 * 60 * 60))
}

/// Record `head` in `history`, and return the last [`KEEP`] entries of it. Runs
/// under the lock.
fn record(root: &Path, head: &str) -> Result<Vec<String>, String> {
    let file = root.join("history");
    let mut history: Vec<String> = std::fs::read_to_string(&file)
        .unwrap_or_default()
        .lines()
        .filter(|l| is_hash(l))
        .map(str::to_string)
        .collect();
    history.retain(|h| h != head);
    history.push(head.to_string());
    let kept = history.split_off(history.len().saturating_sub(KEEP));
    write_atomic(&file, format!("{}\n", kept.join("\n")).as_bytes(), false)?;
    Ok(kept)
}

/// Delete every blob not in `keep`, nor named by any other file
/// ([`named_by_others`]), that `notes` knows can go. A copy of HEAD that cannot
/// be read stops the deleting. Runs under the lock.
fn prune(root: &Path, mut keep: Vec<String>, notes: &mut Notes) -> Result<(), String> {
    // A copy nobody has merged yet still needs its blob.
    keep.extend(named_by_others(root)?);

    let today = today();
    let mut present = snapshots_in(root)?;
    present.retain(|hash| {
        if keep.contains(hash) {
            notes.named(hash);
            return true;
        }
        // One that cannot be deleted now is tried again by the next push.
        !(notes.can_go(hash, today) && std::fs::remove_file(blob_path(root, hash)).is_ok())
    });
    notes.keep_only(&present);
    Ok(())
}

/// The blobs in the folder. Temp files are another push's upload in flight.
fn snapshots_in(root: &Path) -> Result<BTreeSet<String>, String> {
    let dir = root.join("snapshots");
    let entries =
        std::fs::read_dir(&dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    Ok(entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_hash(name))
        .collect())
}
