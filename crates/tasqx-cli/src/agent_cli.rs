//! Where an agent's CLI is on `PATH`, for `tasqx setup` and `tasqx work`
//! alike: an empty `PATH` entry names nothing, and a batch file whose path
//! `cmd.exe` may misread is refused (D316, D326, D343). How each starts what it
//! found is its own.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The file `bin` names on `PATH`. On Windows an `.exe` anywhere on it, or else
/// the `.cmd` shim npm, pnpm and Volta install (D326); an `.exe` keeps winning,
/// so a machine that has both runs the client it always ran. The first one that
/// can be executed, as the system's own lookup picks it, or else the first
/// there is, whose launch says what is wrong. An empty entry names nothing: a
/// stray separator in `PATH` must not offer a file from the directory tasqx was
/// started in (D316, D326).
pub(crate) fn find(bin: &str) -> Option<PathBuf> {
    find_in(bin, &std::env::var_os("PATH")?)
}

pub(crate) fn find_in(bin: &str, path: &OsStr) -> Option<PathBuf> {
    let names = if cfg!(windows) {
        vec![format!("{bin}.exe"), format!("{bin}.cmd")]
    } else {
        vec![bin.to_string()]
    };
    let files = || {
        names.iter().flat_map(|name| {
            entries(path)
                .map(move |d| d.join(name))
                .filter(|f| f.is_file())
        })
    };
    files().find(|f| executable(f)).or_else(|| files().next())
}

/// The directories `path` names, leaving out its empty entries.
pub(crate) fn entries(path: &OsStr) -> impl Iterator<Item = PathBuf> + '_ {
    std::env::split_paths(path).filter(|d| !d.as_os_str().is_empty())
}

/// Whether `f` is a batch file, which only runs through `cmd.exe`.
pub(crate) fn is_shim(f: &Path) -> bool {
    f.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd"))
}

#[cfg(unix)]
fn executable(f: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(f).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(windows)]
fn executable(_: &Path) -> bool {
    true
}

pub(crate) fn on_path(bin: &str) -> bool {
    find(bin).is_some()
}

/// Refuses a shim whose path `cmd.exe` may misread. The standard library quotes
/// the arguments of a batch file, but cannot escape its path, so since Rust
/// 1.101 it starts none whose path holds a percent sign or a caret: a pair of
/// percent signs can name a variable, which would start another file than the
/// one found (D326). Asked here, before anything is started or claimed.
/// `found` is the absolute path that will run, so a relative `PATH` entry gets
/// the answer the same directory gets as an absolute one (D343).
pub(crate) fn refuse_misread(found: &Path, label: &str) -> Result<(), String> {
    if is_shim(found) && found.to_string_lossy().contains(['%', '^']) {
        return Err(format!(
            "{} has a percent sign or a caret in its path, which cmd.exe may read as \
             another path; install {label} in another folder",
            found.display(),
        ));
    }
    Ok(())
}
