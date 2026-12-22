//! The files a run keeps in the temp folder while its agent works, and the
//! ones a killed run left there (task #253).
//!
//! A run that ends removes its own files. One that is killed cannot, so the
//! next `tasqx work` does. What tells the two apart is the operating system,
//! not a process number, which another process can get later: a run holds its
//! context file open, and so does the agent it started, which inherits the
//! handle. The system lets go when the last of them has ended, however it
//! ended.
//!
//! * **Unix**: the handle carries a `flock`. A file that can be locked, nobody
//!   holds.
//! * **Windows**: a file that opens with nothing shared, nobody has open.
//!
//! Anything else is left alone: a file that cannot be opened or locked for
//! whatever reason, one that is still empty, and every name that is not a
//! run's. Files of tasqx 0.18.0 and older had no such handle and another name,
//! `tasqx-work-…`, so a run of one is never taken for dead.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use crate::verbs::write_new;

const PREFIX: &str = "tasqx-run-";

/// The files of this run, removed when it is dropped.
pub(super) struct RunFiles {
    /// The start context, which the agent reads.
    pub(super) context: PathBuf,
    /// Where Codex's hook writes the ids of its sessions (D256).
    pub(super) sessions: Option<PathBuf>,
    held: Option<File>,
}

impl RunFiles {
    /// Write `text` as the start context at `path`, with a file for Codex's
    /// session ids beside it when `sessions`. Never over an existing file, so
    /// a planted file or link is refused. 0600 on Unix; on Windows it takes the
    /// temp folder's rights, which for the user's own %TEMP% admit by default
    /// only the administrators and the system besides the user (D347).
    pub(super) fn write(path: &Path, text: &str, sessions: bool) -> Result<RunFiles, ApiError> {
        let failed = |at: &Path, e: std::io::Error| {
            ApiError::internal(format!("cannot write {}: {e}", at.display()))
        };
        write_new(path, "").map_err(|e| failed(path, e))?;
        let mut files = RunFiles {
            context: path.to_path_buf(),
            sessions: None,
            held: None,
        };
        // Held before it has a byte: `remove_dead` leaves an empty file.
        files.held = Some(hold(path).map_err(|e| failed(path, e))?);
        std::fs::write(path, text).map_err(|e| failed(path, e))?;
        if sessions {
            let at = path.with_extension("sessions");
            write_new(&at, "").map_err(|e| failed(&at, e))?;
            files.sessions = Some(at);
        }
        Ok(files)
    }
}

impl Drop for RunFiles {
    /// The context goes last: it is the one a later run looks for.
    fn drop(&mut self) {
        if let Some(sessions) = &self.sessions {
            let _ = std::fs::remove_file(sessions);
        }
        let _ = std::fs::remove_file(&self.context);
        self.held = None;
    }
}

/// Where the start context of `session` is written: in the temp folder, made
/// absolute, so an agent that changes directory still reaches it and Codex is
/// told a path it can open from anywhere (D347).
pub(super) fn context_path(session: &str) -> Result<PathBuf, ApiError> {
    std::path::absolute(std::env::temp_dir().join(format!("{PREFIX}{session}.md")))
        .map_err(|e| ApiError::internal(format!("cannot find the temp folder: {e}")))
}

/// Remove what killed runs left in `folder`. A failure is no reason to stop
/// this run, so it is not said: the next one tries again.
pub(super) fn remove_dead(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        // Of the entry itself, so a link is not followed.
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if is_file && is_context(&entry.file_name()) {
            remove_if_dead(&entry.path());
        }
    }
}

/// Whether `name` is one [`context_path`] gives: the prefix, a UUID as tasqx
/// writes it, and `.md`.
fn is_context(name: &std::ffi::OsStr) -> bool {
    let session = name
        .to_str()
        .and_then(|n| n.strip_prefix(PREFIX))
        .and_then(|n| n.strip_suffix(".md"));
    session.is_some_and(|s| {
        s.len() == 36
            && s.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
            })
    })
}

fn remove_if_dead(context: &Path) {
    let Some(file) = open_unheld(context) else {
        return;
    };
    // A run between making its file and holding it, and nothing worth
    // removing when it died there.
    if !file.metadata().is_ok_and(|m| m.len() > 0) {
        return;
    }
    // Windows removes nothing that this handle keeps open.
    #[cfg(windows)]
    drop(file);
    let _ = std::fs::remove_file(context.with_extension("sessions"));
    let _ = std::fs::remove_file(context);
}

/// A handle that holds `path` for as long as this process or a child it starts
/// lives. For reading only: on Windows a handle that writes would shut out
/// every reader that does not expect one.
///
/// Best effort: without the lock, on a file system that has none, no later run
/// gets one either and the file stays; without the inheritance the file is
/// held by this process alone.
fn hold(path: &Path) -> std::io::Result<File> {
    let file = File::open(path)?;
    share_with_children(&file);
    Ok(file)
}

#[cfg(unix)]
fn share_with_children(file: &File) {
    use std::os::fd::AsRawFd;
    let _ = file.lock();
    // SAFETY: the descriptor is `file`'s own and open for the call; this only
    // clears its close-on-exec flag.
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) };
}

/// Windows: that it is open is the hold, so only the child's part is left.
#[cfg(windows)]
fn share_with_children(file: &File) {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetHandleInformation(h: *mut core::ffi::c_void, mask: u32, flags: u32) -> i32;
    }
    const HANDLE_FLAG_INHERIT: u32 = 1;
    // SAFETY: the handle is `file`'s own and open for the call; a failure is a
    // return code.
    unsafe {
        SetHandleInformation(
            file.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    };
}

/// `path` when nobody holds it, and held against others while it is open.
#[cfg(unix)]
fn open_unheld(path: &Path) -> Option<File> {
    use std::os::unix::fs::OpenOptionsExt;
    // Not through a link, and not waiting for a writer, should the name have
    // become something else since the folder was read.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

#[cfg(windows)]
fn open_unheld(path: &Path) -> Option<File> {
    use std::os::windows::fs::OpenOptionsExt;
    OpenOptions::new().read(true).share_mode(0).open(path).ok()
}

#[cfg(test)]
mod tests;
