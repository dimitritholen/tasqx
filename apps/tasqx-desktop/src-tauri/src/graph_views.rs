//! The one local file the graph's saved views live in.

use std::fs::{File, TryLockError};
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

/// Saved graph views (D160): presentation state in `appDataDir()`, never in
/// the tasqx store. The host changes the list; what a view means, and when a
/// file is corrupt, is decided in src/state/graphViews.ts.
const VIEWS_FILE: &str = "graph-views.json";

/// Locked around every change, by every window (D350). A file of its own:
/// the views file is replaced by a rename, which would leave a lock behind on
/// the file that was.
const LOCK_FILE: &str = "graph-views.json.lock";

/// How long a change waits for another window's. One takes milliseconds.
const LOCK_WAIT: Duration = Duration::from_secs(5);

/// Hold the lock until the result is dropped, or this process ends.
fn lock_in(dir: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(dir)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK_FILE))?;
    let started = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::Error(err)) => return Err(err),
            Err(TryLockError::WouldBlock) if started.elapsed() >= LOCK_WAIT => {
                return Err(Error::new(
                    ErrorKind::TimedOut,
                    "another window is still changing the saved views",
                ));
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn views_read_in(dir: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(dir.join(VIEWS_FILE)) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Write a temp file beside the target, flush it to disk, then rename it over:
/// a crash mid-write leaves the old file or the new one, never half of either.
/// The caller holds the lock, so the temp file is its own.
fn views_write_in(dir: &Path, contents: &str) -> std::io::Result<()> {
    let tmp = dir.join(format!("{VIEWS_FILE}.tmp"));
    {
        let mut file = File::create(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, dir.join(VIEWS_FILE))
}

fn text_of(file: &Value) -> String {
    format!("{file:#}\n")
}

/// Whether two views are filed under the same project and name.
fn same_view(a: &Value, b: &Value) -> bool {
    a.get("name") == b.get("name")
        && a.get("project").unwrap_or(&Value::Null) == b.get("project").unwrap_or(&Value::Null)
}

/// Take the views in `remove` out of the file and put those in `put` in it,
/// each replacing the one with its project and name. The list is read under
/// the lock it is written under, so whatever another window saved stays.
/// Answers the text the file has now.
fn views_change_in(dir: &Path, put: &[Value], remove: &[Value]) -> std::io::Result<String> {
    let _lock = lock_in(dir)?;
    let mut file: Value = match views_read_in(dir)? {
        Some(text) => serde_json::from_str(&text)?,
        None => json!({ "schema": 1, "views": [] }),
    };
    let is_ours = file.get("schema") == Some(&json!(1));
    let Some(views) = file
        .get_mut("views")
        .and_then(Value::as_array_mut)
        .filter(|_| is_ours)
    else {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "graph-views.json is not a schema 1 list of views",
        ));
    };
    views.retain(|view| !remove.iter().any(|gone| same_view(gone, view)));
    for new in put {
        views.retain(|view| !same_view(new, view));
        views.push(new.clone());
    }
    let text = text_of(&file);
    views_write_in(dir, &text)?;
    Ok(text)
}

/// Take `graph-views.json.corrupt-<unix secs>.bak`, or with `-2`, `-3` before
/// the `.bak` D160 names when an earlier casualty of that second has it. The
/// file is created here, which only one process can do for one name.
fn backup_in(dir: &Path, stamp: u64) -> std::io::Result<PathBuf> {
    let mut suffix = String::new();
    for next in 2_u32.. {
        let path = dir.join(format!("{VIEWS_FILE}.corrupt-{stamp}{suffix}.bak"));
        match File::options().write(true).create_new(true).open(&path) {
            Err(err) if err.kind() == ErrorKind::AlreadyExists => suffix = format!("-{next}"),
            taken => return taken.map(|_| path),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Move an unreadable file aside, start an empty one and answer where the old
/// one is, also when no empty one could be written: no file is no views too. `None` when the file no longer says `seen`: another window moved it,
/// and what is there now may be good.
fn views_quarantine_in(dir: &Path, seen: &str, stamp: u64) -> std::io::Result<Option<PathBuf>> {
    let _lock = lock_in(dir)?;
    if views_read_in(dir)?.as_deref() != Some(seen) {
        return Ok(None);
    }
    let backup = backup_in(dir, stamp)?;
    std::fs::rename(dir.join(VIEWS_FILE), &backup)?;
    // The old file is moved by now, and only this answer says where to. What
    // keeps this from being written also fails the next save, which says so.
    let _ = views_write_in(dir, &text_of(&json!({ "schema": 1, "views": [] })));
    Ok(Some(backup))
}

fn app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn graph_views_read(app: AppHandle) -> Result<Option<String>, String> {
    views_read_in(&app_data_dir(&app)?).map_err(|e| e.to_string())
}

/// `async`, as the wait for another window's lock must not hold up this one.
#[tauri::command(async)]
pub(crate) fn graph_views_change(
    app: AppHandle,
    put: Vec<Value>,
    remove: Vec<Value>,
) -> Result<String, String> {
    views_change_in(&app_data_dir(&app)?, &put, &remove).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub(crate) fn graph_views_quarantine(
    app: AppHandle,
    seen: String,
) -> Result<Option<String>, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    views_quarantine_in(&app_data_dir(&app)?, &seen, stamp)
        .map(|moved| moved.map(|path| path.display().to_string()))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
