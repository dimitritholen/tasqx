//! Clients that npm installed as a `.cmd` shim (task #157).

use super::support::{bin, npm_shims, ran_in_home, run, setup_bin};
use crate::common::scratch;

/// `cmd.exe` expands `%NAME%` in the batch file's own path, so what it runs
/// could be another file than the one setup found, and since Rust 1.101 the
/// standard library starts none with a percent sign or a caret in its path
/// (D326). Refused before anything starts, by a message that says what to do.
#[cfg(windows)]
#[test]
fn a_shim_whose_path_cmd_may_misread_is_refused() {
    for (n, folder) in ["npm 100% x", "npm a^b x", "npm %TASQX_T% x"]
        .into_iter()
        .enumerate()
    {
        let dir = scratch(&format!("misread{n}"));
        // Where `%TASQX_T%` leads: a file setup never looked at.
        for (at, ran) in [(folder, "found"), ("npm other x", "other")] {
            std::fs::create_dir_all(dir.join(at)).unwrap();
            let body = format!("@echo {ran}> \"{}\"\r\n", dir.join("ran.txt").display());
            std::fs::write(dir.join(at).join("codex.cmd"), body).unwrap();
        }
        for flags in [&["--yes"][..], &["--yes", "--force"]] {
            let (code, _, err) = run(bin(&dir)
                .env("PATH", dir.join(folder))
                .env("TASQX_T", "other")
                .args(flags)
                .args(["--only", "codex:mcp"]));
            assert_eq!(code, 1, "{err}");
            assert!(
                err.contains(folder) && err.contains("install Codex in another folder"),
                "{err}"
            );
            assert!(!dir.join("ran.txt").exists(), "{err}");
            assert!(!dir.join("home").exists(), "nothing is created first");
        }
    }
}

/// `cmd.exe` starts only in a directory with a drive letter and falls back to
/// the Windows one, which is not the home that was named (D316). The refusal is
/// setup's own: Windows says something about a network path as well.
#[cfg(windows)]
#[test]
fn a_home_cmd_cannot_start_in_is_refused_for_a_shim() {
    let dir = scratch("unc");
    std::fs::create_dir_all(dir.join("npm")).unwrap();
    std::fs::write(dir.join("npm/codex.cmd"), "@echo ran> \"%~dp0ran.txt\"\r\n").unwrap();
    let local = format!(r"\\?\{}", dir.join("verbatim").display());
    // No such server: a refusal must come before anything looks for it.
    for home in [
        r"\\tasqx-no-such-server.invalid\share\home",
        "//tasqx-no-such-server.invalid/share/home",
        &local,
    ] {
        let (code, _, err) = run(setup_bin(&dir).env("PATH", dir.join("npm")).args([
            "--home",
            home,
            "--yes",
            "--only",
            "codex:mcp",
        ]));
        assert_eq!(code, 1, "{err}");
        assert!(
            err.contains("cmd.exe cannot start in") && err.contains("drive letter"),
            "{err}"
        );
        assert!(!err.contains("network"), "{err}");
        assert!(!dir.join("verbatim").exists(), "nothing is created first");
        assert!(!dir.join("npm/ran.txt").exists(), "{err}");
    }
}

/// That refusal comes before the config under such a home is read (task #211).
/// What a server that is not there answers differs from one lookup to the next,
/// and a config that could not be read hid the reason. The broken one here is
/// on this machine, so the order shows without a network. An `.exe` can start
/// there, and still says what is wrong with the file.
#[cfg(windows)]
#[test]
fn a_home_cmd_cannot_start_in_is_refused_before_its_config_is_read() {
    let dir = scratch("uncfirst");
    for bin_dir in ["npm", "exe"] {
        std::fs::create_dir_all(dir.join(bin_dir)).unwrap();
    }
    std::fs::write(dir.join("npm/codex.cmd"), "@echo ran> \"%~dp0ran.txt\"\r\n").unwrap();
    std::fs::write(dir.join("exe/codex.exe"), b"").unwrap();
    let config = dir.join("home/.codex/config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, "not a config").unwrap();
    let home = format!(r"\\?\{}", dir.join("home").display());
    for (client, says, not) in [
        ("npm", "cmd.exe cannot start in", "cannot be read"),
        ("exe", "cannot be read", "cmd.exe cannot start in"),
    ] {
        for flags in [&["--yes"][..], &["--yes", "--force"]] {
            let (code, _, err) = run(setup_bin(&dir)
                .env("PATH", dir.join(client))
                .args(["--home", &home, "--only", "codex:mcp"])
                .args(flags));
            assert_eq!(code, 1, "{client}: {err}");
            assert!(err.contains(says) && !err.contains(not), "{client}: {err}");
        }
    }
    assert!(!dir.join("npm/ran.txt").exists());
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "not a config");
}

/// Task #157: a client that is only a `.cmd` on `PATH` is on offer, and the
/// argv it registers with is the one an `.exe` gets, word for word.
#[cfg(windows)]
#[test]
fn a_client_installed_as_an_npm_shim_is_offered_and_registers() {
    let dir = scratch("shims");
    let path = npm_shims(&dir);
    let setup = |flags: &[&str]| run(bin(&dir).current_dir(&dir).env("PATH", &path).args(flags));
    let (code, out, err) = setup(&["--list"]);
    assert_eq!(code, 0, "{err}");
    for label in ["Claude Code", "Codex", "Gemini"] {
        assert!(
            out.lines()
                .any(|l| l.starts_with(label) && l.contains("on PATH")),
            "{label} is not on offer: {out}"
        );
    }
    let (code, out, err) = setup(&[
        "--yes",
        "--only",
        "mcp",
        "--only",
        "codex:mcp",
        "--only",
        "gemini:mcp",
    ]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    for (name, argv) in [
        (
            "claude",
            "mcp add --scope user tasqx -- tasqx mcp serve --scope write",
        ),
        ("codex", "mcp add tasqx -- tasqx mcp serve --scope write"),
        (
            "gemini",
            "mcp add --scope user tasqx tasqx -- mcp serve --scope write",
        ),
    ] {
        let calls = std::fs::read_to_string(dir.join(format!("{name}-calls.txt"))).unwrap();
        assert_eq!(calls.lines().collect::<Vec<_>>(), [argv], "{name}");
        ran_in_home(&dir, name, 1);
    }
}

/// A shim that fails says so: its exit code and its stderr reach the reader.
#[cfg(windows)]
#[test]
fn a_failing_shim_is_reported_as_a_failed_registration() {
    let dir = scratch("shimfails");
    let npm = dir.join("npm");
    std::fs::create_dir_all(&npm).unwrap();
    for (says, want) in [
        ("echo no such luck 1>&2", "exited 7: no such luck"),
        ("rem", "exited 7 and printed nothing"),
    ] {
        std::fs::write(
            npm.join("codex.cmd"),
            format!("@echo off\r\n{says}\r\nexit /b 7\r\n"),
        )
        .unwrap();
        let (code, _, err) =
            run(bin(&dir)
                .env("PATH", &npm)
                .args(["--yes", "--only", "codex:mcp"]));
        assert_ne!(code, 0);
        assert!(err.contains(want), "{err}");
    }
}
