//! The `source` key a file is imported under, and the repository it names.

use std::path::Path;

use super::source_identity;

/// The git toplevel above `file`: the nearest ancestor directory (starting at
/// `file`'s own parent) that carries a `.git` entry, file or directory.
///
/// Moved out of `tasqx-cli`'s `import_source` with [`repo_dir`] (#972) so the
/// key the CLI computes and the engine's replace guard agree on which
/// repository a file belongs to.
pub(crate) fn git_toplevel(file: &Path) -> Option<std::path::PathBuf> {
    let mut dir = file.parent()?;
    loop {
        if dir.join(".git").exists() {
            return Some(dir.to_path_buf());
        }
        dir = dir.parent()?;
    }
}

/// The checkout whose directory name keys `toplevel`'s docs (D203): the main
/// checkout when `toplevel` is a linked worktree — its `.git` file names a
/// gitdir whose `commondir` leads back to the main `.git` — and `toplevel`
/// itself otherwise, including whenever that chain cannot be read (a
/// submodule, a bare common dir, a main checkout that moved).
pub(crate) fn repo_dir(toplevel: &Path) -> std::path::PathBuf {
    let main = || -> Option<std::path::PathBuf> {
        let link = std::fs::read_to_string(toplevel.join(".git")).ok()?;
        let gitdir = toplevel.join(link.trim().strip_prefix("gitdir:")?.trim());
        let common = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
        let common = std::fs::canonicalize(gitdir.join(common.trim())).ok()?;
        if common.file_name()? != ".git" {
            return None;
        }
        common.parent().map(Path::to_path_buf)
    };
    main().unwrap_or_else(|| toplevel.to_path_buf())
}

/// The `source` `memory.import` stores for `file` — a doc's identity (D174),
/// so it has to read the same on every machine and from every starting
/// directory. Three cases, in order:
/// 1. `file` is inside a git work tree (found by walking up from its
///    canonicalised directory for a `.git` entry — a worktree's is a FILE,
///    not a directory, so either counts): the toplevel's directory name,
///    then the path relative to that toplevel — `clouter/README.md`. A
///    worktree is named after its MAIN checkout (`repo_dir`), so it keys the
///    same docs the main checkout does.
/// 2. No `.git` above it, but `file` is under the current directory: the
///    cwd's directory name, then the path relative to the canonicalised cwd.
/// 3. Neither (an `../elsewhere` import): the canonicalised absolute path, in
///    in its plain spelling on Windows (D340).
///
/// The leading directory name is #972/D203: without it every repo's
/// `README.md` shared one key, and importing a second repo's silently
/// replaced the first's doc.
///
/// Always `/`-joined, even on Windows, so the same folder imported from
/// either platform names the same doc (task #784).
pub fn import_source(file: &std::path::Path) -> String {
    let canon = canonical(file);
    in_repository(&canon).unwrap_or_else(|| {
        let cwd = std::env::current_dir().and_then(std::fs::canonicalize);
        match cwd.as_deref().map(|cwd| (cwd, canon.strip_prefix(cwd))) {
            Ok((cwd, Ok(rel))) => led_by(cwd, rel),
            _ => absolute(&canon),
        }
    })
}

/// [`import_source`] without its second case (D357): what a daemon keys a
/// file under, whose current directory is not the caller's.
pub(crate) fn import_source_anywhere(file: &Path) -> String {
    let canon = canonical(file);
    in_repository(&canon).unwrap_or_else(|| absolute(&canon))
}

/// `canon` under the name of the repository it is in, when it is in one.
fn in_repository(canon: &Path) -> Option<String> {
    let toplevel = git_toplevel(canon)?;
    let rel = canon.strip_prefix(&toplevel).ok()?;
    Some(led_by(&repo_dir(&toplevel), rel))
}

/// An absolute path in the one spelling that two names of a file share (D340).
pub(crate) fn absolute(canon: &Path) -> String {
    source_identity(&slash_joined(canon)).into_owned()
}

/// `rel`, `/`-joined, under `dir`'s last component — or bare when `dir` has
/// none (the filesystem root).
fn led_by(dir: &std::path::Path, rel: &std::path::Path) -> String {
    match dir.file_name() {
        Some(name) => slash_joined(&std::path::Path::new(name).join(rel)),
        None => slash_joined(rel),
    }
}

/// `rel` spelled with `/`, so a source string is the same text on Windows and
/// on Unix — the one line all three `import_source` branches share, the
/// absolute fallback included (#797).
///
/// Windows-only replace: `\` IS that platform's path separator, so
/// `PathBuf`'s own components already used it. On unix `\` is legal INSIDE a
/// single filename — `docs/a\b.md` is one file, not two path segments — so
/// replacing it there turned a literal backslash into a `/` and made that
/// file compute the same `source` as an unrelated `docs/a/b.md` (#798).
#[cfg(windows)]
fn slash_joined(rel: &std::path::Path) -> String {
    rel.to_string_lossy().replace('\\', "/")
}

#[cfg(not(windows))]
fn slash_joined(rel: &std::path::Path) -> String {
    rel.to_string_lossy().into_owned()
}

/// `file`'s canonical absolute path, or the path as given when the filesystem
/// cannot answer (a broken symlink, a race with an editor).
pub(super) fn canonical(file: &Path) -> std::path::PathBuf {
    std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
}
