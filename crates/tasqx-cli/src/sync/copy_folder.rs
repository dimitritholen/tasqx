//! The folder a copy is kept in, looked at before setup writes to it: whether
//! it holds one already, whether that one is all here, and whether it takes a
//! file (D352).
//!
//! The names are those `tasqx-remote-dir` writes; its module doc has the
//! layout. The connector protocol has no verb that asks (D198).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// What tasqx calls the folder it makes inside a cloud folder.
pub(super) const OWN_FOLDER: &str = "tasqx-sync";

/// What a folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Held {
    /// Nothing, or no folder is there yet.
    Nothing,
    /// A tasqx copy.
    Copy,
    /// A tasqx copy whose HEAD cannot be read yet, and why.
    Arriving(String),
    /// Something that is not a tasqx copy.
    Other,
}

/// How long to wait for a copy that is still arriving, and how a file is read.
#[derive(Clone, Copy)]
pub(super) struct Patience {
    limit: Duration,
    /// Between two looks.
    pause: Duration,
    /// Waiting longer than this is said.
    quiet: Duration,
    /// Reading a file that is only online downloads it, which can take long,
    /// or fail while the cloud client is not running.
    read: fn(&Path) -> io::Result<Vec<u8>>,
}

impl Patience {
    pub(super) const DEFAULT: Patience = Patience {
        limit: Duration::from_secs(60),
        pause: Duration::from_millis(500),
        quiet: Duration::from_secs(1),
        read: |path| std::fs::read(path),
    };
}

/// What `root` holds, waiting up to the limit for a copy that is still
/// arriving. `waiting` runs once, when that takes a moment. The looking is on a
/// thread of its own, because reading a file that is only online can block for
/// longer than the limit.
pub(super) fn settle(
    root: &Path,
    patience: Patience,
    waiting: &mut dyn FnMut(),
) -> Result<Held, String> {
    let (tell, told) = mpsc::channel();
    let folder = root.to_path_buf();
    std::thread::spawn(move || {
        let until = Instant::now() + patience.limit;
        loop {
            let held = look(&folder, patience.read);
            if !matches!(held, Ok(Held::Arriving(_))) || Instant::now() >= until {
                let _ = tell.send(held);
                return;
            }
            std::thread::sleep(patience.pause);
        }
    });
    match told.recv_timeout(patience.quiet) {
        Err(RecvTimeoutError::Timeout) => waiting(),
        ended => return ended.unwrap_or_else(|e| Err(e.to_string())),
    }
    // A little longer than the thread's own limit, so its reason comes first.
    let late = |_| {
        let seconds = patience.limit.as_secs();
        Held::Arriving(format!("reading it took more than {seconds} seconds"))
    };
    told.recv_timeout(patience.limit + patience.pause)
        .unwrap_or_else(|e| Ok(late(e)))
}

/// What `root` holds now.
fn look(root: &Path, read: fn(&Path) -> io::Result<Vec<u8>>) -> Result<Held, String> {
    let names = names_in(root)?;
    if !names.iter().any(|n| n == "HEAD") {
        return Ok(if names.iter().any(|n| is_part_of_a_copy(n)) {
            Held::Arriving("its file HEAD is not there".into())
        } else if names.is_empty() {
            Held::Nothing
        } else {
            Held::Other
        });
    }
    Ok(match read(&root.join("HEAD")) {
        Ok(bytes) if bytes.is_empty() => Held::Arriving("its file HEAD is empty".into()),
        Ok(bytes) if is_version(&bytes) => Held::Copy,
        Ok(_) => Held::Other,
        Err(e) => Held::Arriving(format!("its file HEAD cannot be read: {e}")),
    })
}

/// Whether `root` holds files of something else, by their names alone.
pub(super) fn is_in_use(root: &Path) -> bool {
    names_in(root).is_ok_and(|names| {
        !names.is_empty() && !names.iter().any(|n| n == "HEAD" || is_part_of_a_copy(n))
    })
}

/// The names in `root`, none when it does not exist, without those that a
/// system or a cloud client leaves in every folder.
fn names_in(root: &Path) -> Result<Vec<String>, String> {
    const LEFT_BY_OTHERS: [&str; 6] = [
        "desktop.ini",
        "Thumbs.db",
        ".DS_Store",
        "Icon\r",
        ".dropbox",
        ".directory",
    ];
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{} cannot be read: {e}", root.display())),
    };
    Ok(entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| !LEFT_BY_OTHERS.contains(&name.as_str()))
        .collect())
}

/// Whether `name` is one that only a tasqx copy has beside its HEAD: the
/// connector's own, iCloud's placeholder for one (`.HEAD.icloud`), or a cloud
/// client's second copy of HEAD.
fn is_part_of_a_copy(name: &str) -> bool {
    let placeholder = name
        .strip_prefix('.')
        .and_then(|n| n.strip_suffix(".icloud"));
    let name = placeholder.unwrap_or(name);
    (placeholder.is_some() && name == "HEAD")
        || matches!(name, "history" | "snapshots")
        || name.starts_with("HEAD (")
        || name.starts_with("HEAD.sync-conflict-")
}

/// Whether these are the bytes of a HEAD: a SHA-256 in hex.
fn is_version(bytes: &[u8]) -> bool {
    let text = bytes.trim_ascii();
    text.len() == 64 && text.iter().all(u8::is_ascii_hexdigit)
}

/// A folder that setup made. It goes again when setup ends without
/// [`keep`](Made::keep), unless something is in it by then.
#[derive(Debug)]
pub(super) struct Made(Option<PathBuf>);

impl Made {
    pub(super) fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

/// Make `root` when it is not there, and write a file in it to see that it
/// takes one. The reason when it does not.
pub(super) fn make_writable(root: &Path) -> Result<Made, String> {
    let absent = !root.exists();
    std::fs::create_dir_all(root)
        .map_err(|e| format!("tasqx cannot make {}: {e}", root.display()))?;
    let made = Made(absent.then(|| root.to_path_buf()));
    let probe = root.join(format!(".tasqx-write-probe-{}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|e| format!("tasqx cannot write in {}: {e}", root.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(made)
}

#[cfg(test)]
mod tests;
