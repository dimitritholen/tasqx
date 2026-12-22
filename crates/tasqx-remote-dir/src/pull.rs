//! `pull`: hand back the blob HEAD names, and those its conflict copies name.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::copies::{conflict_copies, Pointer};
use super::head::{not_synced, read_version, Version};
use super::{blob_path, sha256_hex, state_dir, write_atomic, Stop, PULLED};

pub(super) fn pull(root: &Path, out_dir: &Path) -> Result<Value, Stop> {
    let mut handed = Handed {
        out_dir,
        hashes: Vec::new(),
        snapshots: Vec::new(),
    };
    let version = read_version(root)?;
    if let Version::Head(head) = &version {
        // HEAD's own blob missing is retryable, never skipped: HEAD is what
        // the next push must compare with.
        let why = |what| not_synced(root, &format!("the snapshot that its HEAD names {what}"));
        let bytes = read_blob(root, head).map_err(why)?;
        handed.over(head, &bytes)?;
    }
    for (name, pointer) in conflict_copies(root)? {
        // Its blob may still be on its way; the next pull looks again.
        if let Err(why) = hand_over_copy(root, pointer, &mut handed) {
            eprintln!("tasqx-remote-dir: skipping conflict copy {name:?}: {why}");
        }
    }
    if matches!(version, Version::Copies(_)) && handed.hashes.is_empty() {
        // There is a remote, so it is not to be read as an empty one.
        return Err(not_synced(root, "no snapshot that its copies of HEAD name is whole").into());
    }
    // Every hash handed back, so the push that follows knows which conflict
    // copies its caller has merged.
    write_atomic(
        &state_dir()?.join(PULLED),
        json!(handed.hashes).to_string().as_bytes(),
        true,
    )?;
    Ok(json!({ "snapshots": handed.snapshots }))
}

/// What this pull has handed back, each hash once.
struct Handed<'a> {
    out_dir: &'a Path,
    hashes: Vec<String>,
    snapshots: Vec<Value>,
}

impl Handed<'_> {
    fn over(&mut self, hash: &str, bytes: &[u8]) -> Result<(), String> {
        let out: PathBuf = self.out_dir.join(hash);
        write_atomic(&out, bytes, false)?;
        self.snapshots.push(json!({ "version": hash, "path": out }));
        self.hashes.push(hash.to_string());
        Ok(())
    }
}

fn hand_over_copy(root: &Path, pointer: Pointer, handed: &mut Handed) -> Result<(), String> {
    let hash = match pointer {
        Pointer::To(hash) if handed.hashes.contains(&hash) => return Ok(()),
        Pointer::To(hash) => hash,
        Pointer::Arriving(why) => return Err(why),
        Pointer::No => return Err("does not hold a snapshot hash".into()),
    };
    let bytes = read_blob(root, &hash).map_err(|what| format!("its snapshot {what}"))?;
    handed.over(&hash, &bytes)
}

/// The bytes of blob `hash`, or why it is not (yet) whole.
fn read_blob(root: &Path, hash: &str) -> Result<Vec<u8>, String> {
    match std::fs::read(blob_path(root, hash)) {
        Ok(b) if sha256_hex(&b) == hash => Ok(b),
        Ok(_) => Err("does not match its hash".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("is not there".into()),
        Err(e) => Err(format!("cannot be read: {e}")),
    }
}
