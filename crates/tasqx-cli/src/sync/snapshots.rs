//! The snapshot boundary, and what a snapshot is to this store: sealed on the
//! way out, opened on the way in, merged, exported and compared.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tasqx_core::remote::{PushOutcome, Snapshot};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::render::san;

use super::io_error;
use super::run_loop::Remote;
use super::seal::{self, OpenError, SyncKey};
use super::two_passphrases::{way_out, Tried};

/// One pulled snapshot, opened: the remote's version, the export document,
/// and the file holding it, which is what `store.import` is handed.
pub(super) struct Pulled {
    pub(super) version: String,
    /// How a message calls it.
    pub(super) name: String,
    pub(super) doc: Vec<u8>,
    pub(super) path: PathBuf,
}

/// Pull what `remote` holds into the attempt's directory `dir`.
pub(super) fn pull_snapshots(remote: &dyn Remote, dir: &Path) -> Result<Vec<Snapshot>, ApiError> {
    let found = remote.pull(&dir.join("pull"));
    found.map_err(|e| remote.words().error(e))
}

/// Open every snapshot that was pulled from `remote` into `work` as export
/// bytes. The inbound half of the snapshot
/// boundary: all of them are opened before the caller merges any, so one that
/// will not open leaves the store untouched by this pull.
pub(super) fn open_snapshots(
    remote: &dyn Remote,
    work: &Path,
    pulled: Vec<Snapshot>,
    key: &SyncKey,
) -> Result<Vec<Pulled>, ApiError> {
    let open = |s: &Snapshot| -> Result<_, ApiError> {
        let name = remote.words().snapshot(&s.version);
        let blob = std::fs::read(&s.path).map_err(io_error(format!("cannot read {name}")))?;
        match key.open(&blob) {
            // Not refused, only not tried: the passphrase may be right, and an
            // internal error is one that an automatic sync soon tries again.
            Err(e @ OpenError::OutOfMemory(_)) => Err(ApiError::internal(format!(
                "sync: {name} was not opened and nothing it holds was merged: {e}"
            ))),
            tried => Ok(tried),
        }
    };
    let opened = pulled.iter().map(open).collect::<Result<Vec<_>, _>>()?;
    let docs = all_open(remote, &pulled, opened)?;
    pulled
        .into_iter()
        .zip(docs)
        .enumerate()
        .map(|(i, (s, doc))| {
            let path = work.join(format!("opened-{i}.json"));
            std::fs::write(&path, &doc)
                .map_err(io_error(format!("cannot write {}", path.display())))?;
            Ok(Pulled {
                name: remote.words().snapshot(&s.version),
                version: s.version,
                doc,
                path,
            })
        })
        .collect()
}

/// The documents, or why the first that is shut stops the sync.
fn all_open(
    remote: &dyn Remote,
    pulled: &[Snapshot],
    opened: Vec<Result<Vec<u8>, OpenError>>,
) -> Result<Vec<Vec<u8>>, ApiError> {
    let tried = pulled.iter().zip(&opened).map(|(s, opened)| Tried {
        version: s.version.clone(),
        opens: opened.is_ok(),
    });
    let tried: Vec<Tried> = tried.collect();
    let refused = |(s, opened): (&Snapshot, Result<Vec<u8>, OpenError>)| {
        opened.map_err(|e| {
            let is_shut = e == OpenError::Unauthentic;
            let why = remote.folder().and_then(|folder| way_out(folder, &tried));
            if let Some(why) = why.filter(|_| is_shut) {
                return ApiError::bad_request(format!("sync: nothing was merged: {why}"));
            }
            let again = match is_shut {
                true => {
                    ". If another computer made this copy, run `tasqx sync setup` again here, and \
                     type the passphrase of that computer"
                }
                false => "",
            };
            ApiError::bad_request(format!(
                "sync: {} was refused and nothing it holds was merged: {e}{again}",
                remote.words().snapshot(&s.version)
            ))
        })
    };
    pulled.iter().zip(opened).map(refused).collect()
}

/// Seal the export into `dir` and push that. The outbound half of the
/// snapshot boundary: the connector is never handed the export itself.
pub(super) fn push_snapshot(
    remote: &dyn Remote,
    dir: &Path,
    doc: &[u8],
    expected: Option<&str>,
    key: &SyncKey,
) -> Result<PushOutcome, ApiError> {
    let blob = seal::seal(key, doc).map_err(|e| ApiError::internal(format!("sync: {e}")))?;
    let path = dir.join("snapshot.tasqxenc");
    std::fs::write(&path, blob).map_err(io_error(format!("cannot write {}", path.display())))?;
    let pushed = remote.push(&path, expected);
    pushed.map_err(|e| remote.words().error(e))
}

/// Merge one snapshot into the store through `store.import`, `merge: true`.
///
/// By file path, never inline: a real store's export is several megabytes and
/// a daemon refuses a request frame over 1 MiB. The daemon runs as this user
/// on a socket private to this user, so it can read the file we can (D201).
pub(super) fn merge(be: &mut Backend, snapshot: &Pulled) -> Result<Value, ApiError> {
    let path = std::path::absolute(&snapshot.path)
        .map_err(io_error(format!("cannot resolve {}", snapshot.name)))?;
    let params = json!({ "path": path.to_string_lossy(), "merge": true });
    be.call("store.import", &params).map_err(|e| {
        ApiError::new(
            e.code,
            format!("sync: {}: {}", snapshot.name, san(&e.message)),
            e.data,
        )
    })
}

/// Export the store into `dir` by file, for `merge`'s reason, and read it back.
pub(super) fn export(be: &mut Backend, dir: &Path) -> Result<(Vec<u8>, Value), ApiError> {
    let out = dir.join("export.json");
    be.call(
        "store.export",
        &json!({ "out_path": out.to_string_lossy() }),
    )?;
    let bytes = std::fs::read(&out).map_err(io_error(format!("cannot read {}", out.display())))?;
    let doc = serde_json::from_slice(&bytes)
        .map_err(|e| ApiError::internal(format!("sync: the export is not JSON: {e}")))?;
    Ok((bytes, doc))
}

/// Per-store fields of a task that an export carries but a merge never takes
/// from the payload: `_rev` is this store's own concurrency counter (a merge
/// skips its guard, D185) and `urgency` is scored at the instant of export.
/// Two machines holding the same tasks export different values for both.
const LOCAL_TASK_FIELDS: [&str; 2] = ["_rev", "urgency"];

/// Whether a pulled snapshot already holds exactly what this store exports,
/// the per-store fields and `dropped_events` aside. Without that exception two converged machines
/// would each find the other's snapshot different and push on every sync.
pub(super) fn same_store(snapshot: &[u8], export: &Value) -> bool {
    let strip = |mut v: Value| {
        if let Some(tasks) = v.get_mut("tasks").and_then(Value::as_array_mut) {
            for t in tasks.iter_mut().filter_map(Value::as_object_mut) {
                for k in LOCAL_TASK_FIELDS {
                    t.remove(k);
                }
            }
        }
        // Export bookkeeping, not data: the count of withheld `memory.add`
        // events of removed docs (D197) differs between a store that removed
        // the doc and one that only merged the removal (#1127).
        if let Some(o) = v.as_object_mut() {
            o.remove("dropped_events");
        }
        v
    };
    serde_json::from_slice::<Value>(snapshot).is_ok_and(|s| strip(s) == strip(export.clone()))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{document_of, scratch, store, titles};
    use super::*;

    #[test]
    fn merge_ignores_a_dry_run_the_document_asks_for() {
        let dir = scratch("dryrun");
        let mut be = store(&dir, "a");
        let mut doc: Value = serde_json::from_slice(&document_of(&["Theirs"])).unwrap();
        doc["dry_run"] = json!(true);
        let path = dir.join("snap.json");
        std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        let pulled = Pulled {
            version: "v".into(),
            name: "snapshot v".into(),
            doc: Vec::new(),
            path,
        };
        merge(&mut be, &pulled).unwrap();
        assert_eq!(titles(&mut be), ["Theirs"]);
    }

    #[test]
    fn a_snapshot_differing_only_in_rev_and_urgency_is_the_same_store() {
        let doc = |rev: i64, urgency: f64, title: &str| json!({"tasks": [{"id": "t", "_rev": rev, "urgency": urgency, "title": title}]});
        let snap = serde_json::to_vec(&doc(5, 6.0, "a")).unwrap();
        assert!(same_store(&snap, &doc(4, 7.5, "a")));
        assert!(!same_store(&snap, &doc(5, 6.0, "b")));
        assert!(!same_store(b"not json", &doc(5, 6.0, "a")));
    }
}
