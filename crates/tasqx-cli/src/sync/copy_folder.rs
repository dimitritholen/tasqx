//! The folder a copy is kept in, looked at before setup writes to it: whether
//! it holds one already, whether that one is all here, and whether it takes a
//! file (D352).
//!
//! The names are those `tasqx-remote-dir` writes; its module doc has the
//! layout. The connector protocol has no verb that asks (D198).

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use tasqx_core::ApiError;

/// What tasqx calls the folder it makes inside a cloud folder.
pub(super) const OWN_FOLDER: &str = "tasqx-sync";

/// What a folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Held {
    /// Nothing, or no folder is there yet.
    Nothing,
    /// A tasqx copy.
    Copy,
    /// A tasqx copy that is not all here yet, and what is missing.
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
        read: read_small,
    };
}

/// The most that is read of a file: HEAD is 65 bytes and `history` five times
/// that.
const LONGEST: u64 = 4096;

fn read_small(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(LONGEST)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Who waits for a folder, and can stop.
pub(super) trait Waiting {
    /// It takes a moment. Runs once at most.
    fn begun(&mut self);
    /// Wait until `done`, which waits for a moment itself and then tells. An
    /// error is the person's word to stop.
    fn until(&mut self, done: &mut dyn FnMut(Duration) -> bool) -> Result<(), ApiError>;
}

/// Why there is no answer about a folder.
#[derive(Debug)]
pub(super) enum Stopped {
    /// The person stopped the wait.
    Cancelled(ApiError),
    /// The folder will not do, and why.
    Refused(String),
}

impl From<String> for Stopped {
    fn from(why: String) -> Stopped {
        Stopped::Refused(why)
    }
}

/// What `root` holds, waiting up to the limit for a copy that is still
/// arriving. The looking is on a thread of its own, because reading a file that
/// is only online can block for longer than the limit, and `person` can stop
/// the wait all the same.
pub(super) fn settle(
    root: &Path,
    patience: Patience,
    person: &mut dyn Waiting,
) -> Result<Held, Stopped> {
    let (tell, told) = mpsc::channel();
    let folder = root.to_path_buf();
    let began = Instant::now();
    std::thread::spawn(move || loop {
        let held = look(&folder, patience.read);
        if !matches!(held, Ok(Held::Arriving(_))) || began.elapsed() >= patience.limit {
            let _ = tell.send(held);
            return;
        }
        std::thread::sleep(patience.pause);
    });
    let mut answer = None;
    // A little longer than the thread's own limit, so its reason comes first.
    for (limit, last) in [
        (patience.quiet, false),
        (patience.limit + 2 * patience.pause, true),
    ] {
        let mut done = |moment: Duration| match told.recv_timeout(moment) {
            Ok(held) => {
                answer = Some(held);
                true
            }
            Err(RecvTimeoutError::Timeout) => began.elapsed() >= limit,
            Err(RecvTimeoutError::Disconnected) => true,
        };
        person.until(&mut done).map_err(Stopped::Cancelled)?;
        if let Some(held) = answer {
            return held.map_err(Stopped::Refused);
        }
        if !last {
            person.begun();
        }
    }
    let seconds = patience.limit.as_secs();
    Ok(Held::Arriving(format!(
        "reading it took more than {seconds} seconds"
    )))
}

type ReadFile = fn(&Path) -> io::Result<Vec<u8>>;

/// What `root` holds now.
fn look(root: &Path, read: ReadFile) -> Result<Held, String> {
    let names = names_in(root)?;
    let has = |name: &str| names.iter().any(|n| n == name);
    if has("HEAD") {
        return Ok(match read(&root.join("HEAD")) {
            Ok(bytes) if bytes.is_empty() => Held::Arriving("its file HEAD is empty".into()),
            Ok(bytes) => match version_in(&bytes) {
                Some(version) => named_by(root, "HEAD", version),
                None => Held::Other,
            },
            Err(e) => Held::Arriving(format!("its file HEAD cannot be read: {e}")),
        });
    }
    // As the connector does: a second copy of HEAD stands in for one that is
    // gone, but not for one that is on its way.
    if !has(".HEAD.icloud") {
        for name in names.iter().filter(|n| is_second_head(n)) {
            let bytes = read(&root.join(name)).unwrap_or_default();
            if let Some(version) = version_in(&bytes) {
                return Ok(named_by(root, name, version));
            }
        }
    }
    let history = || match read(&root.join("history")) {
        Ok(bytes) => version_in(&bytes).is_some(),
        Err(_) => true,
    };
    let part = names.iter().any(|n| is_part_of_a_copy(n)) || (has("history") && history());
    Ok(if part {
        Held::Arriving("its file HEAD is not there".into())
    } else if names.is_empty() {
        Held::Nothing
    } else {
        Held::Other
    })
}

/// A copy, once the snapshot that `file` names is here too.
fn named_by(root: &Path, file: &str, version: &str) -> Held {
    if root.join("snapshots").join(version).is_file() {
        Held::Copy
    } else {
        Held::Arriving(format!(
            "the snapshot that its file {file} names is not there"
        ))
    }
}

/// Whether `root` holds files of something else, by their names alone.
pub(super) fn is_in_use(root: &Path) -> bool {
    names_in(root).is_ok_and(|names| {
        !names.is_empty()
            && !names
                .iter()
                .any(|n| n == "HEAD" || n == "history" || is_part_of_a_copy(n))
    })
}

/// Whether a tasqx copy is right in `root`, by the names alone: nothing is
/// read, which for a file that is only online would download it.
pub(super) fn holds_a_copy_itself(root: &Path) -> bool {
    names_in(root).is_ok_and(|names| {
        let has = |name: &str| names.iter().any(|n| n == name);
        has("snapshots") && (has("HEAD") || has("history") || has(".HEAD.icloud"))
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

/// Whether `name` alone shows a tasqx copy: its folder of snapshots, iCloud's
/// placeholder for HEAD or `history`, or a second copy of HEAD whose name only
/// a cloud client gives.
fn is_part_of_a_copy(name: &str) -> bool {
    matches!(name, "snapshots" | ".HEAD.icloud" | ".history.icloud")
        || name.starts_with("HEAD (")
        || name.starts_with("HEAD.sync-conflict-")
}

/// Whether `name` may be a cloud client's second copy of HEAD. What it holds
/// has to tell: OneDrive's `HEAD-<computer>` can be anybody's file.
fn is_second_head(name: &str) -> bool {
    ["HEAD (", "HEAD.sync-conflict-", "HEAD ", "HEAD-"]
        .iter()
        .any(|start| name.starts_with(start))
}

/// The version on the first line: a SHA-256 in hex.
fn version_in(bytes: &[u8]) -> Option<&str> {
    let line = std::str::from_utf8(bytes).ok()?.lines().next()?.trim();
    (line.len() == 64 && line.bytes().all(|b| b.is_ascii_hexdigit())).then_some(line)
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
