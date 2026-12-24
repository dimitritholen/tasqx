//! The two processes of a test binary: the outer one owns the folder and waits,
//! the inner one runs the tests in it.
//!
//! A second process rather than an exit hook, because the harness ends a run
//! with a failed test through `process::exit`, which on Windows calls no exit
//! hooks, and because a test that aborts or overflows its stack runs none
//! anywhere.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::folder::{self, Folder};
use crate::processes::Family;

/// Names the folder to the inner process and to everything the tests start, so
/// that a test binary a test starts uses it too and makes none of its own.
const FOLDER: &str = "TASQX_TEST_SCRATCH";

/// Called before `main` of every test binary.
pub(crate) extern "C" fn start() {
    if let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) {
        if folder.is_dir() {
            folder::hold(&folder);
            return;
        }
    }
    match outer(&std::env::temp_dir()) {
        Ok(code) => std::process::exit(code),
        // Not a reason to fail the tests: they run in the plain temp folder.
        Err(e) => say(&format!(
            "no folder for this run, so it leaves its files: {e}"
        )),
    }
}

/// Runs the tests in a folder of their own and returns their exit code. An error
/// means they have not run.
fn outer(base: &Path) -> std::io::Result<i32> {
    for (left, why) in folder::sweep(base) {
        say(&format!("an earlier run left {}: {why}", left.display()));
    }
    let folder = Folder::new(base)?;
    let family = Family::new();
    let code = match family.run(&mut inner(&folder.path)?) {
        Ok(code) => code,
        Err(e) => {
            let _ = folder.remove();
            return Err(e);
        }
    };
    for process in family.stop_the_rest() {
        say(&format!("stopped {process}, which outlived the tests"));
    }
    finish(folder, code != 0);
    Ok(code)
}

/// This same command, in `folder`.
fn inner(folder: &Path) -> std::io::Result<Command> {
    let mut args = std::env::args_os();
    let name = args.next();
    let mut command = Command::new(std::env::current_exe()?);
    command.args(args).env(FOLDER, folder);
    for temp in ["TMPDIR", "TEMP", "TMP"] {
        command.env(temp, folder);
    }
    called(&mut command, name);
    Ok(command)
}

#[cfg(unix)]
fn called(command: &mut Command, name: Option<OsString>) {
    if let Some(name) = name {
        std::os::unix::process::CommandExt::arg0(command, name);
    }
}

#[cfg(not(unix))]
fn called(_: &mut Command, _: Option<OsString>) {}

fn finish(folder: Folder, failed: bool) {
    if failed && crate::keep() {
        say(&format!("kept {}", folder.keep().display()));
        return;
    }
    let path = folder.path.clone();
    if let Err(e) = folder.remove() {
        say(&format!(
            "could not remove {}: {e}. The next run tries again",
            path.display()
        ));
    }
}

fn say(what: &str) {
    eprintln!("tasqx-scratch: {what}");
}
