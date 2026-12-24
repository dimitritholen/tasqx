//! The folder of one run, and the sweep of those that killed runs left.
//!
//! Beside each folder `tasqx-t<pid>` is a file `tasqx-t<pid>.lock`, locked for
//! as long as a process of the run lives. The operating system lets go of a lock
//! when its process ends, also when it is killed, so a lock that can be taken
//! proves that nobody uses the folder any more. No age is needed, and a run that
//! takes hours is as safe from its neighbours as one that takes a second.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

/// Short, because a Unix socket below the folder has some hundred bytes for its
/// whole path and macOS spends half of them on its temp folder.
const PREFIX: &str = "tasqx-t";
const LOCK: &str = ".lock";

/// A folder this process made, and the lock that says it is in use.
pub(crate) struct Folder {
    pub(crate) path: PathBuf,
    lock_path: PathBuf,
    _lock: File,
}

impl Folder {
    /// A new folder in `base`.
    pub(crate) fn new(base: &Path) -> io::Result<Folder> {
        let pid = std::process::id();
        // A name is taken when a folder that could not be removed had the same
        // process id.
        for n in 0..100 {
            let name = match n {
                0 => format!("{PREFIX}{pid}"),
                _ => format!("{PREFIX}{pid}-{n}"),
            };
            if let Some(folder) = Folder::named(base, &name)? {
                return Ok(folder);
            }
        }
        Err(io::Error::other("every name for it is taken"))
    }

    /// The folder `name`, or `None` when the name is taken.
    fn named(base: &Path, name: &str) -> io::Result<Option<Folder>> {
        let lock_path = lock_of(&base.join(name));
        let lock = match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(None),
            Err(e) => return Err(e),
        };
        // Another run's sweep can get to the new file before this lock does. It
        // then holds the lock, or has removed the file already.
        if lock.try_lock_shared().is_err() || !lock_path.exists() {
            return Ok(None);
        }
        let path = base.join(name);
        std::fs::create_dir(&path)?;
        Ok(Some(Folder {
            path,
            lock_path,
            _lock: lock,
        }))
    }

    /// Removes the folder. When that fails the lock file stays, so that a later
    /// run's sweep tries again.
    pub(crate) fn remove(self) -> io::Result<()> {
        remove_dir(&self.path)?;
        std::fs::remove_file(&self.lock_path)
    }

    /// Leaves the folder for whoever wants to look in it: without a lock file no
    /// sweep touches it.
    pub(crate) fn keep(self) -> PathBuf {
        let _ = std::fs::remove_file(&self.lock_path);
        self.path
    }
}

fn lock_of(folder: &Path) -> PathBuf {
    let mut name = folder.as_os_str().to_owned();
    name.push(LOCK);
    PathBuf::from(name)
}

/// Holds the lock of `folder` until this process ends, so that the folder is in
/// use even when the process that made it is gone.
pub(crate) fn hold(folder: &Path) {
    if let Ok(file) = File::open(lock_of(folder)) {
        if file.try_lock_shared().is_ok() {
            std::mem::forget(file);
        }
    }
}

/// Removes the folders in `base` whose run is over, and returns those it could
/// not remove, each with the reason.
pub(crate) fn sweep(base: &Path) -> Vec<(PathBuf, io::Error)> {
    let Ok(entries) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| folder_name(entry.file_name().to_str()?).map(|name| base.join(name)))
        .filter_map(|folder| sweep_one(&folder).err().map(|e| (folder, e)))
        .collect()
}

fn sweep_one(folder: &Path) -> io::Result<()> {
    let lock_path = lock_of(folder);
    // Gone already, or in use: neither is this run's business.
    let Ok(lock) = OpenOptions::new().read(true).write(true).open(&lock_path) else {
        return Ok(());
    };
    if lock.try_lock().is_err() {
        return Ok(());
    }
    remove_dir(folder)?;
    match std::fs::remove_file(&lock_path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The folder a lock file belongs to, when `file` is a name [`Folder::new`]
/// makes: `tasqx-t`, digits, and perhaps `-` and digits.
fn folder_name(file: &str) -> Option<&str> {
    let folder = file.strip_suffix(LOCK)?;
    let number = folder.strip_prefix(PREFIX)?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let ours = match number.split_once('-') {
        Some((pid, n)) => digits(pid) && digits(n),
        None => digits(number),
    };
    ours.then_some(folder)
}

fn remove_dir(path: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
