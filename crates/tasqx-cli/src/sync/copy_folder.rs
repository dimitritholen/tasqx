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

use super::cloud_folders::CloudFolder;
use reading::look;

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
    /// A file that is not tasqx's has the name of one that tasqx writes.
    Taken(PathBuf),
}

/// How long to wait for a copy that is still arriving, and how a file is read.
#[derive(Clone, Copy)]
pub(super) struct Patience {
    limit: Duration,
    /// Between two looks.
    pause: Duration,
    /// Waiting longer than this is said.
    quiet: Duration,
    /// How much longer than `limit` to wait for the looking thread's own
    /// reason, before the read itself is what took too long.
    grace: Duration,
    /// Reading a file that is only online downloads it, which can take long,
    /// or fail while the cloud client is not running.
    read: fn(&Path) -> io::Result<Vec<u8>>,
}

impl Patience {
    pub(super) const DEFAULT: Patience = Patience {
        limit: Duration::from_secs(60),
        pause: Duration::from_millis(500),
        quiet: Duration::from_secs(1),
        grace: Duration::from_secs(1),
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
        (patience.limit + patience.grace, true),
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

/// Which of `folders` hold a tasqx copy, right in them or in tasqx's own folder,
/// by the names alone. Empty when a folder does not answer at once: the list
/// that this marks is not to wait for a cloud client.
pub(super) fn which_hold_a_copy(folders: &[CloudFolder]) -> Vec<bool> {
    const AT_ONCE: Duration = Duration::from_millis(40);
    let paths: Vec<PathBuf> = folders.iter().map(|f| f.path.clone()).collect();
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let holds =
            |p: &PathBuf| holds_a_copy_itself(&p.join(OWN_FOLDER)) || holds_a_copy_itself(p);
        let _ = tell.send(paths.iter().map(holds).collect());
    });
    told.recv_timeout(AT_ONCE).unwrap_or_default()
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

/// Whether `name` alone shows a tasqx copy: its folder of snapshots, or iCloud's
/// placeholder for HEAD or `history`.
fn is_part_of_a_copy(name: &str) -> bool {
    matches!(name, "snapshots" | ".HEAD.icloud" | ".history.icloud")
}

/// The folders that setup made, each inside the one before it. They go again when
/// setup ends without [`keep`](Made::keep), up to one that has something in it by
/// then. A folder that was there before is not among them.
#[derive(Debug, Default)]
pub(super) struct Made(Vec<PathBuf>);

impl Made {
    pub(super) fn keep(mut self) {
        self.0.clear();
    }

    /// Make `root`, and what it is in, one at a time: that tells which of them
    /// are new, also when another program makes one meanwhile.
    fn folder(root: &Path) -> io::Result<Made> {
        let mut made = Made::default();
        let absent: Vec<&Path> = root.ancestors().take_while(|dir| !dir.exists()).collect();
        for dir in absent.into_iter().rev() {
            match std::fs::create_dir(dir) {
                Ok(()) => made.0.push(dir.to_path_buf()),
                Err(_) if dir.is_dir() => {}
                Err(e) => return Err(e),
            }
        }
        Ok(made)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // The innermost first. It takes only an empty one.
        for dir in self.0.iter().rev() {
            if std::fs::remove_dir(dir).is_err() {
                return;
            }
        }
    }
}

/// Make `root` when it is not there, and write a file in it to see that it
/// takes one. The reason when it does not.
pub(super) fn make_writable(root: &Path) -> Result<Made, String> {
    let made =
        Made::folder(root).map_err(|e| format!("tasqx cannot make {}: {e}", root.display()))?;
    let probe = root.join(format!(".tasqx-write-probe-{}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|e| format!("tasqx cannot write in {}: {e}", root.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(made)
}

mod reading;
#[cfg(test)]
mod tests;
