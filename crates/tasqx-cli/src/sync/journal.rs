//! A setup's journal (D337): what was there before a setup changed anything,
//! so that one which fails, or is killed, halfway is put back whole.
//!
//! `<store>.sync.setup` is written before the first change and holds the
//! connector's name, the files directly in the folder of its settings, the id
//! of its last setup, the key file and the state file, each as it was (or absent). The steps then
//! run in one order — the id, the connector's `configure`, the key, the state — and
//! the record is removed only once the last of them succeeded. A step that
//! fails puts back from the record; so does the next sync, setup or
//! disconnect of the store when it finds a record left by a process that was
//! killed. Putting back compares each file with the record and writes only one
//! that differs, so a write that failed after its rename is put back too, and
//! one that never happened costs nothing. A record of another task file, which
//! had the name before, is not put back but removed ([`is_of_this_store`]).
//!
//! A record that a tasqx up to 0.19.0 left is of the folder that every store in
//! the directory shares (D374). That one is put back by whichever of them takes
//! the connector's lock next, before that one reads it ([`put_back_shared`],
//! D351). The record then says so, and its own store puts back only the key and
//! the state: by then the folder can hold a later setup of another store.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use super::io_error;
use super::kept_in::KeptIn;
use super::lock::SyncLock;
use super::setup_id::setup_id_path;
use super::state::{files_beside, journal_path, key_path, read_if_present, read_state, state_path};

mod record;

use record::{Files, Record};

/// A setup under way: its record is on disk until [`Journal::finish`].
pub(super) struct Journal {
    store: PathBuf,
    record: Record,
}

impl Journal {
    /// Read what is there now and write it down, before any change. A file
    /// that cannot be read, or a record that cannot be written, stops the
    /// setup with nothing changed.
    ///
    /// `id` is that of the setup, which goes into the state that it writes.
    pub(super) fn begin(store: &Path, name: &str, id: &str) -> Result<Journal, ApiError> {
        Journal::begin_in(KeptIn::Own, store, name, Some(id.to_string()))
    }

    fn begin_in(
        kept_in: KeptIn,
        store: &Path,
        name: &str,
        id: Option<String>,
    ) -> Result<Journal, ApiError> {
        let dir = kept_in.dir(store, name)?;
        let record = Record {
            files: Some(files_in(&dir)?),
            setup_id: Some(read_if_present(&setup_id_path(&dir))?),
            becomes: id,
            connector: name.to_string(),
            kept_in,
            key: read_if_present(&key_path(store))?,
            state: read_if_present(&state_path(store))?,
        };
        record.write(&journal_path(store))?;
        let store = store.to_path_buf();
        Ok(Journal { store, record })
    }

    /// Whether the connector's files are what they were: the same folder or
    /// bucket set up again.
    pub(super) fn connector_unchanged(&self) -> Result<bool, ApiError> {
        let dir = self.record.dir(&self.store)?;
        Ok(Some(files_in(&dir)?) == self.record.files)
    }

    /// A step failed: put back what the record holds and answer `failed`, with
    /// what could not be put back when something could not.
    pub(super) fn fail(&self, failed: ApiError) -> ApiError {
        match roll_back(&self.store, &self.record) {
            Ok(()) => failed,
            Err(why) => ApiError {
                message: format!(
                    "{}. What was there could not all be put back ({why}); the next `tasqx \
                     sync` or setup of this store tries again",
                    failed.message
                ),
                ..failed
            },
        }
    }

    /// Every step succeeded: the record goes. One that cannot be removed would
    /// undo this setup later, so the setup is failed and put back now.
    pub(super) fn finish(self) -> Result<(), ApiError> {
        let path = journal_path(&self.store);
        remove_if_present(&path).map_err(|e| self.fail(e))
    }
}

/// Put back a setup that a killed process left halfway, when there is one.
/// The store's lock is held. For the shared folder this takes the connector's
/// too, for as long as it takes, and taking it puts that folder back.
pub(super) fn recover(store: &Path, refused: &str) -> Result<(), ApiError> {
    let path = journal_path(store);
    let Some(bytes) = read_if_present(&path)? else {
        return Ok(());
    };
    let record = Record::from_json(&bytes).ok_or_else(|| {
        ApiError::internal(format!(
            "sync: {} is not a valid setup record; remove it and run `tasqx sync setup` again",
            path.display()
        ))
    })?;
    if !is_of_this_store(store, &record)? {
        return remove_if_present(&path);
    }
    let (_connector, record) = match record.kept_in {
        KeptIn::Own => (None, record),
        KeptIn::Shared => {
            let lock = SyncLock::connector(store, &record.connector, refused)?;
            let files = None;
            (Some(lock), Record { files, ..record })
        }
    };
    roll_back(store, &record).map_err(|why| not_put_back(&path, &why, refused))
}

/// Whether the state beside `store` is the one from before the setup of
/// `record`, or the one that it wrote. Another is of a task file that has the
/// name now, and the record stayed when the one before it was renamed or
/// removed. An older tasqx gave its setup no id that the record names.
fn is_of_this_store(store: &Path, record: &Record) -> Result<bool, ApiError> {
    let Some(id) = &record.becomes else {
        return Ok(true);
    };
    let path = state_path(store);
    if read_if_present(&path)? == record.state {
        return Ok(true);
    }
    let now = read_state(&path).ok().flatten();
    Ok(now.and_then(|state| state.setup).as_ref() == Some(id))
}

/// Put back the shared folder of the connector `name` from every record beside
/// `store` that still holds it, this store's or another's. The connector's
/// lock is held, so the setup that left such a record is over. One that does
/// not parse names no connector and is its own store's to report.
pub(super) fn put_back_shared(store: &Path, name: &str, refused: &str) -> Result<(), ApiError> {
    for path in files_beside(store, ".sync.setup")? {
        let record = read_if_present(&path)?.and_then(|bytes| Record::from_json(&bytes));
        let Some(record) = record.filter(|r| r.kept_in == KeptIn::Shared && r.connector == name)
        else {
            continue;
        };
        if record.files.is_none() {
            continue;
        }
        let failed = restore_settings(store, &record);
        if !failed.is_empty() {
            return Err(not_put_back(&path, &failed.join("; "), refused));
        }
        let own = Record {
            files: None,
            ..record
        };
        own.write(&path)?;
    }
    Ok(())
}

fn not_put_back(record: &Path, why: &str, refused: &str) -> ApiError {
    ApiError::internal(format!(
        "sync: a setup stopped halfway, and putting back the connection from before it failed \
         ({why}), so {refused}; {} holds what is put back",
        record.display()
    ))
}

/// Put back each file the record holds, each on its own, and remove the
/// record once all of them are back. The failures, joined, when any.
fn roll_back(store: &Path, record: &Record) -> Result<(), String> {
    let mut failed = restore_settings(store, record);
    let own = [
        (key_path(store), &record.key),
        (state_path(store), &record.state),
    ];
    for (path, saved) in own {
        failed.extend(restore(&path, saved.as_deref()).err().map(|e| e.message));
    }
    if failed.is_empty() {
        failed.extend(
            remove_if_present(&journal_path(store))
                .err()
                .map(|e| e.message),
        );
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

/// Put back the connector's folder and the id of its setup, unless that was
/// done. The failures.
fn restore_settings(store: &Path, record: &Record) -> Vec<String> {
    let Some(files) = &record.files else {
        return Vec::new();
    };
    let dir = match record.dir(store) {
        Ok(dir) => dir,
        Err(e) => return vec![e.message],
    };
    let mut failed = restore_files(&dir, files);
    if let Some(id) = &record.setup_id {
        let id = restore(&setup_id_path(&dir), id.as_deref());
        failed.extend(id.err().map(|e| e.message));
    }
    failed
}

/// Put the connector's folder back to `files`: those it holds now and did not
/// then go, and each of `files` is put back. The failures.
fn restore_files(dir: &Path, files: &Files) -> Vec<String> {
    let mut failed = Vec::new();
    match files_in(dir) {
        Ok(now) => {
            let extra = now.keys().filter(|name| !files.contains_key(*name));
            for name in extra {
                failed.extend(remove_if_present(&dir.join(name)).err().map(|e| e.message));
            }
        }
        Err(e) => failed.push(e.message),
    }
    for (name, bytes) in files {
        failed.extend(
            restore(&dir.join(name), Some(bytes))
                .err()
                .map(|e| e.message),
        );
    }
    failed
}

/// Make `path` hold `saved` (absent when `None`), writing only when it differs.
fn restore(path: &Path, saved: Option<&[u8]>) -> Result<(), ApiError> {
    if read_if_present(path).ok().as_ref().map(Option::as_deref) == Some(saved) {
        return Ok(());
    }
    match saved {
        None => remove_if_present(path),
        Some(bytes) => tasqx_core::atomic_file::write_atomic(path, bytes, Some(0o600))
            .map_err(io_error(format!("cannot write {}", path.display()))),
    }
}

/// The regular files directly in `dir`, by name; none when it does not exist.
/// A name that is not UTF-8 cannot be written down, so it stops the setup.
fn files_in(dir: &Path) -> Result<Files, ApiError> {
    let cannot = |e| io_error(format!("cannot read {}", dir.display()))(e);
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(cannot(e)),
    };
    let mut files = BTreeMap::new();
    for entry in entries {
        let path = entry.map_err(cannot)?.path();
        if path.is_file() {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_str()
                .ok_or_else(|| {
                    ApiError::internal(format!("sync: {} has no UTF-8 name", path.display()))
                })?;
            files.insert(name.to_string(), std::fs::read(&path).map_err(cannot)?);
        }
    }
    Ok(files)
}

fn remove_if_present(path: &Path) -> Result<(), ApiError> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(io_error(format!("cannot remove {}", path.display()))(e))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
