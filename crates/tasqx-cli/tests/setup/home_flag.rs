//! `--home` moves every client setup runs, and nothing outside it is written.

#[cfg(unix)]
use super::support::fake_cli;
use super::support::{bin, ran_in_home, run, setup_bin};
#[cfg(windows)]
use super::support::{fake_exes, npm_shims, row};
use crate::common::scratch;
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;

/// The three config files under `home`, each filled with a marker.
#[cfg(windows)]
fn real_configs(home: &Path) -> Vec<(PathBuf, String)> {
    [
        ".codex/config.toml",
        ".claude.json",
        ".gemini/settings.json",
    ]
    .iter()
    .map(|f| {
        let (path, text) = (home.join(f), format!("the owner's own {f}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &text).unwrap();
        (path, text)
    })
    .collect()
}

/// Task #141 (D316): on Windows `--home` did not reach the CLIs setup runs.
/// Codex finds its home through the known-folder API and Claude Code through
/// an inherited `CLAUDE_CONFIG_DIR`, so both registered tasqx in the real
/// config. Run with the tools' own variables unset, then pointing at the real
/// config, then with `--force`, whose `mcp remove` must stay inside as well.
/// Started from the real home, whose settings Gemini would take for the
/// workspace's and migrate.
#[cfg(windows)]
#[test]
fn home_keeps_every_registration_inside_it_on_windows() {
    home_keeps_every_registration_inside_it("isolated", |dir| fake_exes(dir).into());
}

/// The same promise when each client is only a `.cmd` shim on `PATH`, as npm
/// installs it (task #157, D326).
#[cfg(windows)]
#[test]
fn home_keeps_every_registration_inside_it_for_npm_shims() {
    home_keeps_every_registration_inside_it("isolatedshims", npm_shims);
}

/// `clients` puts the three fakes under a scratch directory and returns the
/// `PATH` that finds them. A relative entry in it is relative to that
/// directory; setup is started one level down, in `real`.
#[cfg(windows)]
fn home_keeps_every_registration_inside_it(tag: &str, clients: fn(&Path) -> std::ffi::OsString) {
    for inherited in [false, true] {
        for item in ["codex:mcp", "mcp", "gemini:mcp"] {
            let dir = scratch(tag);
            let path = std::env::join_paths(std::env::split_paths(&clients(&dir)).map(|entry| {
                if entry.is_absolute() {
                    entry
                } else {
                    Path::new("..").join(entry)
                }
            }))
            .unwrap();
            let real = dir.join("real");
            let owned = real_configs(&real);
            let setup = |flags: &[&str]| {
                let mut c = bin(&dir);
                c.env("PATH", &path).current_dir(&real);
                for (var, at) in [
                    ("CODEX_HOME", real.join(".codex")),
                    ("CLAUDE_CONFIG_DIR", real.clone()),
                    ("GEMINI_CLI_HOME", real.clone()),
                ] {
                    if inherited {
                        c.env(var, at);
                    }
                }
                run(c.args(flags).args(["--only", item]))
            };
            let untouched = || {
                for (path, text) in &owned {
                    assert_eq!(
                        &std::fs::read_to_string(path).unwrap(),
                        text,
                        "{item}, inherited {inherited}: wrote {}",
                        path.display()
                    );
                }
            };

            let (code, out, err) = setup(&["--yes"]);
            untouched();
            assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
            // Setup reads back what the tool wrote, so both used one home.
            let (_, out, _) = setup(&["--list"]);
            let line = row(&out, item);
            assert!(
                line.contains("installed") && !line.contains("not installed"),
                "{item}, inherited {inherited}: {out}"
            );

            // A read-only registration, so `--force` removes and then adds.
            let own = dir.join("home").join(match item {
                "codex:mcp" => ".codex/config.toml",
                "mcp" => ".claude.json",
                _ => ".gemini/settings.json",
            });
            let text = std::fs::read_to_string(&own).unwrap();
            std::fs::write(&own, text.replace("write", "read")).unwrap();
            let (code, out, err) = setup(&["--yes", "--force"]);
            untouched();
            assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
            assert!(row(&out, item).contains("updated"), "{out}");
            let name = item.strip_suffix(":mcp").unwrap_or("claude");
            let calls = std::fs::read_to_string(dir.join(format!("{name}-calls.txt"))).unwrap();
            let verbs: Vec<&str> = calls
                .lines()
                .map(|l| l.split(' ').nth(1).unwrap())
                .collect();
            assert_eq!(verbs, ["add", "remove", "add"], "{calls}");
            ran_in_home(&dir, name, 3);
        }
    }
}

/// A relative `--home` reaches the tools as the absolute directory it names.
#[cfg(windows)]
#[test]
fn a_relative_home_is_the_same_home_for_the_tool_on_windows() {
    let dir = scratch("relative");
    let path = fake_exes(&dir);
    let owned = real_configs(&dir.join("real"));
    let (code, out, err) = run(setup_bin(&dir)
        .current_dir(&dir)
        .env("PATH", &path)
        .args(["--home", "home", "--yes"])
        .args(["--only", "codex:mcp", "--only", "mcp"])
        .args(["--only", "gemini:mcp"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    for f in [
        ".codex/config.toml",
        ".claude.json",
        ".gemini/settings.json",
    ] {
        assert!(dir.join("home").join(f).is_file(), "{f}: {out}");
    }
    for (path, text) in &owned {
        assert_eq!(&std::fs::read_to_string(path).unwrap(), text);
    }
}

/// The same leak on Linux and macOS (D316): there `HOME` moves all three
/// tools, unless a variable that outranks it is inherited.
#[cfg(unix)]
#[test]
fn an_inherited_config_directory_does_not_outrank_home() {
    let dir = scratch("inherited");
    let tools = [
        ("claude", "CLAUDE_CONFIG_DIR"),
        ("codex", "CODEX_HOME"),
        ("gemini", "GEMINI_CLI_HOME"),
    ];
    let mut homes = Vec::new();
    for (name, var) in tools {
        let seen = dir.join(format!("{name}-override.txt"));
        let then = format!("printf '%s' \"${{{var}-unset}}\" > '{}'", seen.display());
        homes.push((fake_cli(&dir, name, &then).2, seen));
    }
    let real = dir.join("real");
    let (code, out, err) = run(bin(&dir)
        .env("PATH", dir.join("bin"))
        .current_dir(&dir)
        .env("CODEX_HOME", &real)
        .env("CLAUDE_CONFIG_DIR", &real)
        .env("GEMINI_CLI_HOME", &real)
        .args(["--yes", "--only", "mcp"])
        .args(["--only", "codex:mcp", "--only", "gemini:mcp"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    for (name, _) in tools {
        ran_in_home(&dir, name, 1);
    }
    for (home, seen) in homes {
        assert_eq!(
            std::fs::read_to_string(home).unwrap(),
            dir.join("home").display().to_string()
        );
        assert_eq!(
            std::fs::read_to_string(&seen).unwrap(),
            "unset",
            "{}",
            seen.display()
        );
    }
}

/// A relative `--home` and a relative `PATH` entry both still name what they
/// named where setup was started, though the tool runs inside the home. A
/// file that cannot be executed is passed over, as the system's own lookup does.
#[cfg(unix)]
#[test]
fn a_relative_home_and_path_resolve_where_setup_was_started() {
    let dir = scratch("relative");
    let (_, calls, home) = fake_cli(&dir, "codex", "");
    std::fs::create_dir_all(dir.join("plain")).unwrap();
    std::fs::write(dir.join("plain/codex"), "not a program\n").unwrap();
    let (code, out, err) = run(setup_bin(&dir)
        .current_dir(&dir)
        .env("PATH", "plain:bin")
        .args(["--home", "home", "--yes", "--only", "codex:mcp"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(calls.is_file());
    let seen = PathBuf::from(std::fs::read_to_string(home).unwrap());
    assert!(seen.is_absolute(), "{}", seen.display());
    assert_eq!(
        seen.canonicalize().unwrap(),
        dir.join("home").canonicalize().unwrap()
    );
    ran_in_home(&dir, "codex", 1);
}

/// The home `--home` names is made before the `PATH` the client gets is worked
/// out, so a `PATH` that cannot be made absolute (a relative entry, where the
/// directory setup was started in is gone) fails the registration and still
/// leaves the home, as it always did.
#[cfg(unix)]
#[test]
fn the_home_is_made_before_the_path_the_client_gets() {
    let dir = scratch("homefirst");
    fake_cli(&dir, "codex", "");
    let gone = dir.join("gone");
    std::fs::create_dir_all(&gone).unwrap();
    let path = format!("{}:relative", dir.join("bin").display());
    let tasqx = bin(&dir);
    // `cd` there, take the directory away, then run setup on `path`.
    let script = "cd \"$1\" && rmdir \"$1\" && PATH=\"$2\" && shift 2 && exec \"$@\"";
    let mut c = std::process::Command::new("/bin/sh");
    c.args(["-c", script, "sh"])
        .arg(&gone)
        .arg(&path)
        .arg(tasqx.get_program())
        .args(tasqx.get_args())
        .args(["--yes", "--only", "codex:mcp"]);
    for (k, v) in tasqx.get_envs().filter(|(k, _)| *k != "PATH") {
        match v {
            Some(v) => c.env(k, v),
            None => c.env_remove(k),
        };
    }
    let (code, out, err) = run(&mut c);
    assert_ne!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.contains("PATH"), "stdout: {out}\nstderr: {err}");
    assert!(dir.join("home").is_dir(), "stdout: {out}\nstderr: {err}");
}
