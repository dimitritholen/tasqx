//! How an MCP registration is read from each client's own config, and written
//! through that client's own command.

use super::support::{all_clients, bin, row, run};
#[cfg(unix)]
use super::support::{fake_claude, fake_cli, ran_in_home, setup_bin};
use crate::common::scratch;
#[cfg(unix)]
use std::path::Path;

#[test]
fn list_reads_the_mcp_registration_from_claude_json() {
    let dir = scratch("mcpjson");
    std::fs::create_dir_all(dir.join("home")).unwrap();
    let (_, out, _) = run(bin(&dir).args(["--list", "--only", "mcp"]));
    assert!(row(&out, "mcp").contains("not installed"), "{out}");

    std::fs::write(
        dir.join("home/.claude.json"),
        r#"{"mcpServers":{"other":{}}, "projects":{"/x":{"mcpServers":{"tasqx":{}}}}}"#,
    )
    .unwrap();
    let (_, out, _) = run(bin(&dir).args(["--list", "--only", "mcp"]));
    assert!(
        row(&out, "mcp").contains("not installed"),
        "a project-scoped registration is not the user-scope one: {out}"
    );

    for stale in [
        r#"{"command":"tasqx"}"#,
        r#"{"command":"tasqx","args":["mcp","serve"]}"#,
        r#"{"command":"other","args":["mcp","serve","--scope","write"]}"#,
    ] {
        std::fs::write(
            dir.join("home/.claude.json"),
            format!(r#"{{"mcpServers":{{"tasqx":{stale}}}}}"#),
        )
        .unwrap();
        let (_, out, _) = run(bin(&dir).args(["--list", "--only", "mcp"]));
        assert!(row(&out, "mcp").contains("differs"), "{stale}: {out}");
    }

    for ours in ["tasqx", "/usr/local/bin/tasqx"] {
        std::fs::write(
            dir.join("home/.claude.json"),
            format!(
                r#"{{"mcpServers":{{"tasqx":{{"command":"{ours}","args":["mcp","serve","--scope","write"]}}}}}}"#
            ),
        )
        .unwrap();
        let (_, out, _) = run(bin(&dir).args(["--list", "--only", "mcp"]));
        let line = row(&out, "mcp");
        assert!(
            line.contains("installed") && !line.contains("not installed"),
            "{ours}: {out}"
        );
    }
}

#[cfg(unix)]
#[test]
fn yes_registers_mcp_through_claude_mcp_add_at_user_scope_under_the_given_home() {
    let dir = scratch("claude");
    let (path, calls, home) = fake_claude(&dir, "");
    let (code, out, err) = run(bin(&dir)
        .env("PATH", &path)
        .args(["--yes", "--only", "mcp"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let called = std::fs::read_to_string(&calls).expect("claude was called");
    assert_eq!(
        called.lines().collect::<Vec<_>>(),
        ["mcp add --scope user tasqx -- tasqx mcp serve --scope write"]
    );
    assert_eq!(
        std::fs::read_to_string(&home).unwrap(),
        dir.join("home").display().to_string(),
        "claude must register into the --home profile, not the real one"
    );
    assert!(row(&out, "mcp").contains("installed"), "{out}");
}

/// A `tasqx mcp serve` (read-only) registration, the one earlier READMEs gave.
#[cfg(unix)]
fn read_only_registration(dir: &Path) {
    std::fs::create_dir_all(dir.join("home")).unwrap();
    std::fs::write(
        dir.join("home/.claude.json"),
        r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve"]}}}"#,
    )
    .unwrap();
}

#[cfg(unix)]
#[test]
fn a_differing_mcp_registration_is_kept_by_yes_and_replaced_with_force() {
    let dir = scratch("mcpdiffers");
    read_only_registration(&dir);
    let (path, calls, home) = fake_claude(&dir, "");

    let (code, out, err) = run(bin(&dir)
        .env("PATH", &path)
        .args(["--yes", "--only", "mcp"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(row(&out, "mcp").contains("--force"), "{out}");
    assert!(!calls.exists(), "a kept registration must not call claude");

    let (code, out, err) = run(bin(&dir)
        .env("PATH", &path)
        .args(["--yes", "--force", "--only", "mcp"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(
        std::fs::read_to_string(&calls)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [
            "mcp remove --scope user tasqx",
            "mcp add --scope user tasqx -- tasqx mcp serve --scope write"
        ]
    );
    assert_eq!(
        std::fs::read_to_string(&home).unwrap(),
        dir.join("home").display().to_string()
    );
    ran_in_home(&dir, "claude", 2);
    assert!(row(&out, "mcp").contains("updated"), "{out}");
}

#[cfg(unix)]
#[test]
fn a_failed_remove_reports_failure_and_adds_nothing() {
    let dir = scratch("mcpremovefails");
    read_only_registration(&dir);
    let (path, calls, _) = fake_claude(&dir, "echo nope >&2; exit 1");
    let (code, out, err) = run(bin(&dir)
        .env("PATH", &path)
        .args(["--yes", "--force", "--only", "mcp"]));
    assert_ne!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.contains("claude mcp remove"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&calls)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["mcp remove --scope user tasqx"]
    );
}

/// The argv the real CLIs accepted (see `setup::agent_tools::Tool`), received by fakes,
/// each under the `--home` it was given.
#[cfg(unix)]
#[test]
fn yes_registers_mcp_through_codex_and_gemini_with_their_own_argv() {
    let dir = scratch("others");
    let (path, codex_calls, codex_home) = fake_cli(&dir, "codex", "");
    let (_, gemini_calls, gemini_home) = fake_cli(&dir, "gemini", "");
    let (code, out, err) = run(bin(&dir).env("PATH", &path).args([
        "--yes",
        "--only",
        "codex:mcp",
        "--only",
        "gemini:mcp",
    ]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    let lines = |p: &Path| -> Vec<String> {
        std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .map(String::from)
            .collect()
    };
    assert_eq!(
        lines(&codex_calls),
        ["mcp add tasqx -- tasqx mcp serve --scope write"]
    );
    assert_eq!(
        lines(&gemini_calls),
        ["mcp add --scope user tasqx tasqx -- mcp serve --scope write"]
    );
    for h in [codex_home, gemini_home] {
        assert_eq!(
            std::fs::read_to_string(h).unwrap(),
            dir.join("home").display().to_string()
        );
    }
    assert!(row(&out, "codex:mcp").contains("installed"), "{out}");
    assert!(row(&out, "gemini:mcp").contains("installed"), "{out}");
}

#[cfg(unix)]
#[test]
fn codex_and_gemini_registrations_are_read_from_their_own_config_files() {
    let dir = scratch("readcfg");
    let (path, calls, _) = fake_cli(&dir, "codex", "");
    fake_cli(&dir, "gemini", "");
    std::fs::create_dir_all(dir.join("home/.codex")).unwrap();
    std::fs::create_dir_all(dir.join("home/.gemini")).unwrap();
    std::fs::write(
        dir.join("home/.codex/config.toml"),
        "[mcp_servers.tasqx]\ncommand = \"tasqx\"\nargs = [\"mcp\", \"serve\", \"--scope\", \"write\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("home/.gemini/settings.json"),
        r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve"]}}}"#,
    )
    .unwrap();
    let (_, out, _) = run(bin(&dir).env("PATH", &path).args(["--list"]));
    let line = row(&out, "codex:mcp");
    assert!(
        line.contains("installed") && !line.contains("not installed"),
        "{out}"
    );
    assert!(row(&out, "gemini:mcp").contains("differs"), "{out}");

    // A kept codex registration never calls codex.
    let (code, out, _) = run(bin(&dir)
        .env("PATH", &path)
        .args(["--yes", "--only", "codex:mcp"]));
    assert_eq!(code, 0);
    assert!(
        row(&out, "codex:mcp").contains("already installed"),
        "{out}"
    );
    assert!(!calls.exists());
}

/// A config the client reads and setup cannot is a state of its own: never
/// "not installed", never written, not even with `--force` (D326).
#[test]
fn a_config_that_cannot_be_read_is_unreadable_and_left_alone() {
    let dir = scratch("unreadable");
    let path = all_clients(&dir);
    for (item, file, broken) in [
        ("mcp", ".claude.json", "{\"mcpServers\": {"),
        ("mcp", ".claude.json", "[]"),
        ("mcp", ".claude.json", "{\"mcpServers\": 3}"),
        ("codex:mcp", ".codex/config.toml", "[mcp_servers.tasqx\n"),
        ("codex:mcp", ".codex/config.toml", "mcp_servers = 3\n"),
        ("gemini:mcp", ".gemini/settings.json", "{\"a\": 1,}"),
        ("gemini:mcp", ".gemini/settings.json", "{} /* open"),
    ] {
        let at = dir.join("home").join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, broken).unwrap();
        let setup = |flags: &[&str]| {
            run(bin(&dir)
                .env("PATH", &path)
                .args(flags)
                .args(["--only", item]))
        };
        let (code, out, _) = setup(&["--list"]);
        assert_eq!(code, 0);
        assert!(row(&out, item).contains("unreadable"), "{broken}: {out}");
        assert!(!row(&out, item).contains("installed"), "{broken}: {out}");
        for flags in [&["--yes"][..], &["--yes", "--force"]] {
            let (code, out, err) = setup(flags);
            assert_eq!(code, 1, "{broken}: {out}{err}");
            assert!(err.contains("cannot be read"), "{broken}: {err}");
            assert_eq!(std::fs::read_to_string(&at).unwrap(), broken);
        }
        std::fs::remove_file(&at).unwrap();
    }
    for name in ["claude", "codex", "gemini"] {
        assert!(!dir.join(format!("{name}-calls.txt")).exists(), "{name}");
    }
}

/// Gemini strips comments from its settings, so setup reads past them too;
/// comment marks inside a string are text.
#[test]
fn gemini_settings_with_comments_are_read() {
    let dir = scratch("comments");
    let path = all_clients(&dir);
    let at = dir.join("home/.gemini/settings.json");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    for (args, state) in [
        (r#""mcp", "serve", "--scope", "write""#, "installed"),
        (r#""mcp", "serve""#, "differs"),
    ] {
        std::fs::write(
            &at,
            format!(
                "// mine: \"quoted\"\n{{\n  /* two\n lines */ \"url\": \"http://x/*y*/\\\"//\",\n  \
                 \"mcpServers\": {{ \"tasqx\": {{ \"command\": \"tasqx\", // here\n \"args\": [{args}] }} }}\n}}\n"
            ),
        )
        .unwrap();
        let (_, out, _) =
            run(bin(&dir)
                .env("PATH", &path)
                .args(["--list", "--only", "gemini:mcp"]));
        let line = row(&out, "gemini:mcp");
        assert!(
            line.contains(state) && !line.contains("not installed"),
            "{state}: {out}"
        );
    }
}

/// Without `--home` Claude Code and Gemini follow an inherited override, so
/// setup reads the config it names: a registration there is not "not
/// installed", and one just made is found again. The overrides point at the
/// scratch, and the fakes write nowhere else. Not on Windows, where setup
/// without `--home` finds the developer's own profile whatever `HOME` says;
/// the unit test on `config_in` covers the rule there.
#[cfg(unix)]
#[test]
fn without_home_the_config_an_override_names_is_the_one_read() {
    let dir = scratch("override");
    let path = all_clients(&dir);
    for (item, var, file) in [
        ("mcp", "CLAUDE_CONFIG_DIR", ".claude.json"),
        ("gemini:mcp", "GEMINI_CLI_HOME", ".gemini/settings.json"),
    ] {
        let own = dir.join(var);
        std::fs::create_dir_all(own.join(file).parent().unwrap()).unwrap();
        let setup = |flags: &[&str]| {
            run(setup_bin(&dir)
                .current_dir(&dir)
                .env("PATH", &path)
                .env("HOME", dir.join("home"))
                .env(var, &own)
                .args(flags)
                .args(["--only", item]))
        };
        std::fs::write(
            own.join(file),
            r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve"]}}}"#,
        )
        .unwrap();
        let (_, out, _) = setup(&["--list"]);
        assert!(row(&out, item).contains("differs"), "{out}");
        let (code, out, err) = setup(&["--yes", "--force"]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(row(&out, item).contains("updated"), "{out}");
        assert!(std::fs::read_to_string(own.join(file))
            .unwrap()
            .contains("write"));
    }
}
