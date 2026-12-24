//! The temp folder of the workspace's tests: one per test binary, removed when
//! the binary ends, however it ends.
//!
//! A test binary takes part by naming this crate once in its root file:
//!
//! ```ignore
//! use tasqx_scratch as _;
//! ```
//!
//! Before its `main`, the binary then starts itself a second time with the temp
//! folder pointed at a folder of this run (`run.rs`). The first process waits,
//! stops what the tests left running, and removes the folder. So every
//! `std::env::temp_dir()`, `tempfile` and child process of a test lands in it,
//! without a change to the test. A test that wants a folder calls [`dir`].
//!
//! A run that was killed leaves its folder behind; the next test binary that
//! starts in the same temp folder removes it (`folder.rs`).
//!
//! `TASQX_KEEP_SCRATCH=1` keeps the folder of a run in which a test failed.

mod folder;
mod processes;
mod run;

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Set to keep the folder of a failed test.
pub const KEEP: &str = "TASQX_KEEP_SCRATCH";

/// Runs `run::start` before `main`, which is the only moment at which no test
/// thread has read the environment yet. This is the section each platform's C
/// runtime calls its start-up functions from.
#[used]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
#[cfg_attr(target_vendor = "apple", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(all(unix, not(target_vendor = "apple")), link_section = ".init_array")]
static BEFORE_MAIN: extern "C" fn() = run::start;

/// A folder of one test, removed when this is dropped.
#[derive(Debug)]
pub struct Scratch(PathBuf);

/// A new, empty folder for one test. `tag` says in its name whose it is.
///
/// # Panics
/// When the folder cannot be made.
pub fn dir(tag: &str) -> Scratch {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tasqx-{tag}-{}-{n}", std::process::id()));
    std::fs::create_dir(&path)
        .unwrap_or_else(|e| panic!("making the scratch folder {}: {e}", path.display()));
    Scratch(path)
}

/// Removes the folder of a test, for a fixture that owns more than a folder and
/// has a `Drop` of its own. Keeps it when the test failed and [`KEEP`] is set.
/// A folder that is still in use stays; the end of the run removes it, or says
/// why it could not.
pub fn remove(path: &Path) {
    if !(keep() && std::thread::panicking()) {
        let _ = std::fs::remove_dir_all(path);
    }
}

fn keep() -> bool {
    std::env::var_os(KEEP).is_some_and(|v| !v.is_empty() && v != "0")
}

impl Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        remove(&self.0);
    }
}
