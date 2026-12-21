//! Which file on `PATH` counts as the client.

use super::support::{bin, run};
#[cfg(unix)]
use super::support::{fake_cli, setup_bin, write_script};
#[cfg(windows)]
use super::support::{fake_exes, npm_shims};
#[cfg(windows)]
use crate::common;
use crate::common::scratch;
#[cfg(windows)]
use std::process::Command;

/// Windows looks beside the running program before `PATH`, so a `codex.exe`
/// next to `tasqx.exe` was launched in place of the one setup had found.
#[cfg(windows)]
#[test]
fn with_home_the_client_found_on_path_wins_over_one_beside_tasqx_on_windows() {
    let dir = scratch("beside");
    let path = fake_exes(&dir);
    // The decoy's own scratch is `<dir>/decoy`, so it leaves its calls there.
    let beside = fake_exes(&dir.join("decoy"));
    let exe = beside.join("tasqx.exe");
    std::fs::copy(common::tasqx_exe(), &exe).unwrap();
    let like = bin(&dir);
    let mut c = Command::new(&exe);
    for (k, v) in like.get_envs() {
        match v {
            Some(v) => c.env(k, v),
            None => c.env_remove(k),
        };
    }
    let (code, out, err) =
        run(c
            .args(like.get_args())
            .env("PATH", &path)
            .args(["--yes", "--only", "codex:mcp"]));
    assert!(
        !dir.join("decoy/codex-calls.txt").exists(),
        "launched the codex.exe beside tasqx.exe: {out}{err}"
    );
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(dir.join("codex-calls.txt").is_file());
}

/// A client that starts another program, as Gemini's launcher starts `node`,
/// still finds it through a relative `PATH` entry, which names a directory
/// where setup was started. An empty entry names nothing (D316, D326): the
/// directory setup was started in is no place to find a program.
#[cfg(unix)]
#[test]
fn a_client_finds_its_own_programs_through_relative_path_entries() {
    let dir = scratch("childpath");
    let (_, calls, _) = fake_cli(
        &dir,
        "codex",
        "in_runtime || exit 5; if in_start_dir; then exit 6; fi",
    );
    std::fs::create_dir_all(dir.join("runtime")).unwrap();
    for f in ["runtime/in_runtime", "in_start_dir"] {
        write_script(&dir.join(f), "#!/bin/sh\nexit 0\n");
    }
    for path in ["bin:runtime:", ":bin:runtime", "bin::runtime"] {
        let (code, out, err) = run(setup_bin(&dir).current_dir(&dir).env("PATH", path).args([
            "--home",
            "home",
            "--yes",
            "--force",
            "--only",
            "codex:mcp",
        ]));
        assert_eq!(code, 0, "{path}\nstdout: {out}\nstderr: {err}");
        std::fs::remove_file(dir.join("home/.codex/config.toml")).unwrap();
    }
    assert!(calls.is_file());
}

/// A client that lies in the directory setup was started in is not on `PATH`
/// because of an empty entry.
#[test]
fn an_empty_path_entry_offers_nothing_from_the_current_directory() {
    let dir = scratch("emptyentry");
    let here = dir.join("checkout");
    std::fs::create_dir_all(&here).unwrap();
    #[cfg(windows)]
    for f in ["codex.cmd", "gemini.exe"] {
        std::fs::write(here.join(f), "@exit /b 0\r\n").unwrap();
    }
    #[cfg(unix)]
    for f in ["codex", "gemini"] {
        write_script(&here.join(f), "#!/bin/sh\nexit 0\n");
    }
    let sep = if cfg!(windows) { ";" } else { ":" };
    let other = dir.join("nopath");
    for path in [
        format!("{}{sep}", other.display()),
        format!("{sep}{}", other.display()),
        format!("{0}{sep}{sep}{0}", other.display()),
    ] {
        let (code, out, _) = run(bin(&dir)
            .current_dir(&here)
            .env("PATH", &path)
            .arg("--list"));
        assert_eq!(code, 0);
        assert!(
            !out.contains("codex:mcp") && !out.contains("gemini:mcp"),
            "{path}: {out}"
        );
    }
}

/// An `.exe` anywhere on `PATH` still wins over a shim, one found first
/// included, so a machine with both keeps the client it had (D326).
#[cfg(windows)]
#[test]
fn an_exe_later_on_path_wins_over_a_shim() {
    let dir = scratch("both");
    let shims = npm_shims(&dir);
    // The `.exe` clients' own scratch is `<dir>/native`: calls land there.
    let native = fake_exes(&dir.join("native"));
    let path = std::env::join_paths(std::env::split_paths(&shims).chain([native])).unwrap();
    let (_, out, err) =
        run(bin(&dir)
            .current_dir(&dir)
            .env("PATH", &path)
            .args(["--yes", "--only", "codex:mcp"]));
    assert!(!dir.join("codex-calls.txt").exists(), "{out}{err}");
    assert!(dir.join("native/codex-calls.txt").is_file(), "{out}{err}");
}
