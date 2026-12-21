//! Running a tool's own CLI under setup's home.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::agent_tools::Tool;
use super::on_path::{entries, find, is_shim};
use super::Home;

/// What to launch for `tool`, which `find` detected as `found`. With `--home`,
/// that very file: Windows looks beside `tasqx.exe` before `PATH`, and a
/// relative `PATH` entry means something else once the tool starts in the home
/// (D316). A shim is that very file without `--home` too, because Windows adds
/// only `.exe` to a bare name (D326).
///
/// A shim `cmd.exe` cannot be trusted with is refused here, before anything is
/// started or created: one whose path it would expand, and one that `startable`
/// refuses.
pub(super) fn program(tool: &Tool, home: &Home, found: Option<PathBuf>) -> Result<PathBuf, String> {
    if !home.given && !found.as_deref().is_some_and(is_shim) {
        return Ok(tool.bin.into());
    }
    let found = found.ok_or_else(|| format!("failed: `{}` is not on PATH", tool.bin))?;
    let found =
        std::path::absolute(&found).map_err(|e| format!("failed: {}: {e}", found.display()))?;
    if is_shim(&found) {
        // One percent sign is a letter to `cmd.exe`; a pair can be a variable.
        if found.to_string_lossy().matches('%').count() > 1 {
            return Err(format!(
                "failed: {} has percent signs in its path, which cmd.exe would expand; \
                 install {} in another folder",
                found.display(),
                tool.label
            ));
        }
    }
    startable(tool, home, &found)?;
    Ok(found)
}

/// Whether `found` can start in the home `--home` names. `cmd.exe`, which runs a
/// shim, cannot in a directory without a drive letter (a network share, or the
/// `\\?\` spelling of a local one), and starts in the Windows one instead (D316).
pub(super) fn startable(tool: &Tool, home: &Home, found: &Path) -> Result<(), String> {
    if !home.given || !is_shim(found) {
        return Ok(());
    }
    let dir = std::path::absolute(&home.dir)
        .map_err(|e| format!("failed: {}: {e}", home.dir.display()))?;
    if dir.to_string_lossy().starts_with(r"\\") {
        return Err(format!(
            "failed: `{}` is a batch file, and cmd.exe cannot start in {}; use a \
             home whose path starts with a drive letter, such as C:",
            tool.bin,
            dir.display()
        ));
    }
    Ok(())
}

/// The `PATH` a tool gets, or `None` for the one setup has. A launcher finds
/// its interpreter there, so an empty entry, which would have it look in the
/// directory it starts in, is left out; and when it `moves` to another
/// directory a relative entry (`C:tools` included) is made to go on naming what
/// it does where setup was started. A `PATH` that needs neither is not set
/// again, because setting it changes the order Windows looks in.
pub(super) fn child_path(path: &OsStr, moves: bool) -> Result<Option<OsString>, String> {
    let empty = std::env::split_paths(path).any(|d| d.as_os_str().is_empty());
    if !moves && !empty {
        return Ok(None);
    }
    let kept: Vec<PathBuf> = entries(path)
        .map(|d| if moves { std::path::absolute(d) } else { Ok(d) })
        .collect::<Result<_, _>>()
        .map_err(|e| format!("failed: PATH: {e}"))?;
    std::env::join_paths(kept)
        .map(Some)
        .map_err(|e| format!("failed: PATH: {e}"))
}

/// `program`, with its home set to setup's, so `--home` reaches the profile
/// the tool writes as well as the one setup reads (D316).
pub(super) fn command(
    tool: &Tool,
    home: &Home,
    program: &Path,
) -> Result<std::process::Command, String> {
    // The standard library starts a `.cmd` through the system's `cmd.exe` and
    // quotes the arguments for it, or refuses one it cannot pass intact, so no
    // command line is put together here (D326).
    let mut c = std::process::Command::new(program);
    if is_shim(program) {
        // A shim runs a bare `node`, which `cmd.exe` looks for in the current
        // directory first: a `node.exe` in the project setup was started in
        // must not run in its place.
        c.env("NoDefaultCurrentDirectoryInExePath", "1");
    }
    // Codex puts its config under $CODEX_HOME when set, which would split what
    // setup reads (`<home>/.codex`) from where `codex mcp add` writes.
    c.env_remove("CODEX_HOME");
    let mut dir = home.dir.clone();
    if home.given {
        dir = std::path::absolute(&dir)
            .map_err(|e| format!("failed: {}: {e}", home.dir.display()))?;
        let (var, sub) = tool.home_var;
        // `HOME` moves all three on Linux and macOS, so only an inherited
        // override can lead one out. On Windows Codex asks the known-folder
        // API and ignores `USERPROFILE`, so each tool is told its directory,
        // which Codex refuses when it does not exist.
        let at = if cfg!(windows) {
            dir.join(sub)
        } else {
            dir.clone()
        };
        std::fs::create_dir_all(&at)
            .map_err(|e| format!("failed: cannot create {}: {e}", at.display()))?;
        if cfg!(windows) {
            c.env(var, at);
        } else {
            c.env_remove(var);
        }
        // Gemini migrates the settings of the directory it starts in, and
        // Codex loads a project config from there.
        c.current_dir(&dir);
    }
    if let Some(path) = std::env::var_os("PATH") {
        if let Some(path) = child_path(&path, home.given)? {
            c.env("PATH", path);
        }
    }
    c.env("HOME", &dir);
    #[cfg(windows)]
    c.env("USERPROFILE", &dir);
    Ok(c)
}

/// Runs `<tool> <argv>` under setup's home.
pub(super) fn cli(tool: &Tool, home: &Home, argv: &[&str]) -> Result<(), String> {
    let mut c = command(tool, home, &program(tool, home, find(tool.bin))?)?;
    match c.args(argv).output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            // Some launchers say what is wrong on stdout.
            let mut why = String::from_utf8_lossy(&out.stderr);
            if why.trim().is_empty() {
                why = String::from_utf8_lossy(&out.stdout);
            }
            let why = match why.trim() {
                "" => " and printed nothing".to_string(),
                why => format!(": {why}"),
            };
            Err(format!(
                "failed: `{} {} {}` exited {}{why}",
                tool.bin,
                argv[0],
                argv[1],
                out.status
                    .code()
                    .map_or("on a signal".into(), |c| c.to_string()),
            ))
        }
        Err(e) => Err(format!("failed: cannot run `{}`: {e}", tool.bin)),
    }
}
