//! Where an agent tool's command is on `PATH`, and whether it is a batch file.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The file `bin` names on `PATH`. On Windows an `.exe` anywhere on it, or else
/// the `.cmd` shim npm, pnpm and Volta install (D326); an `.exe` keeps winning,
/// so a machine that has both runs the client it always ran. The first one that
/// can be executed, as the system's own lookup picks it, or else the first
/// there is, whose launch says what is wrong. An empty entry names nothing: a
/// stray separator in `PATH` must not offer a file from the directory setup was
/// started in (D316, D326).
pub(super) fn find(bin: &str) -> Option<PathBuf> {
    find_in(bin, &std::env::var_os("PATH")?)
}

pub(super) fn find_in(bin: &str, path: &OsStr) -> Option<PathBuf> {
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
pub(super) fn entries(path: &OsStr) -> impl Iterator<Item = PathBuf> + '_ {
    std::env::split_paths(path).filter(|d| !d.as_os_str().is_empty())
}

/// Whether `f` is a batch file, which only runs through `cmd.exe`.
pub(super) fn is_shim(f: &Path) -> bool {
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

pub(super) fn on_path(bin: &str) -> bool {
    find(bin).is_some()
}
