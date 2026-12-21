//! `tasqx setup` through the real binary (D159).
//!
//! Every case points `--home` at a scratch directory, so nothing here reads or
//! writes the developer's own `~/.claude`, `~/.codex` or `~/.gemini`, and `PATH`
//! at a directory holding at most fake CLIs, and `TASQX_DB` at a path that must
//! still not exist afterwards: setup is gated ahead of the store open.

mod common;

use common::scratch;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The variables that move a tool's config past `HOME`.
const OVERRIDES: [&str; 3] = ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "GEMINI_CLI_HOME"];

/// The binary with its store and config inside `dir` and none of `OVERRIDES`
/// inherited: an agent host exports them for its own sessions, and a fake CLI
/// that follows one would write that host's real config.
fn setup_bin(dir: &Path) -> Command {
    std::fs::create_dir_all(dir.join("nopath")).unwrap();
    stub_claude(&dir.join("nopath"));
    let mut c = common::bin(&dir.join("cfg"), &dir.join("tasks.db"));
    for var in OVERRIDES {
        c.env_remove(var);
    }
    c.env("PATH", dir.join("nopath")).arg("setup");
    c
}

/// `setup_bin` with `--home <dir>/home`.
fn bin(dir: &Path) -> Command {
    let mut c = setup_bin(dir);
    c.arg("--home").arg(dir.join("home"));
    c
}

/// A `claude` that does nothing, so the tool counts as on PATH. On Windows
/// `on_path` only asks whether a `claude.exe` file exists, and no case that
/// runs there spawns it, so an empty file stands in.
fn stub_claude(bin_dir: &Path) {
    #[cfg(unix)]
    {
        let f = bin_dir.join("claude");
        if !f.exists() {
            write_script(&f, "#!/bin/sh\nexit 0\n");
        }
    }
    #[cfg(windows)]
    std::fs::write(bin_dir.join("claude.exe"), b"").unwrap();
}

/// Write an executable script from a child `sh`, so this multi-threaded test
/// binary never holds a write fd on it: a sibling test's forked child would
/// inherit that fd, and running the script meanwhile fails with ETXTBSY.
#[cfg(unix)]
fn write_script(path: &Path, text: &str) {
    let ok = Command::new("sh")
        .args([
            "-c",
            "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"",
            "sh",
        ])
        .arg(path)
        .arg(text)
        .status()
        .unwrap()
        .success();
    assert!(ok, "cannot write {}", path.display());
}

fn run(c: &mut Command) -> (i32, String, String) {
    let out: Output = c.output().expect("run tasqx setup");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn skill_path(dir: &Path, name: &str) -> PathBuf {
    dir.join("home/.claude/skills").join(name).join("SKILL.md")
}

fn repo_skill(name: &str) -> Vec<u8> {
    std::fs::read(root().join(".claude/skills").join(name).join("SKILL.md"))
        .expect("the repo's skill file")
}

/// The line of `text` naming `item`, for asserting what one row says.
fn row<'a>(text: &'a str, item: &str) -> &'a str {
    text.lines()
        .find(|l| l.split_whitespace().next() == Some(item))
        .unwrap_or_else(|| panic!("no row for {item} in:\n{text}"))
}

#[test]
fn yes_installs_both_skills_byte_equal_and_a_rerun_changes_nothing() {
    let dir = scratch("yes");
    let (code, out, err) =
        run(bin(&dir).args(["--yes", "--only", "tasqx-workflow", "--only", "retro"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    for name in ["tasqx-workflow", "retro"] {
        assert_eq!(
            std::fs::read(skill_path(&dir, name)).expect("installed skill"),
            repo_skill(name),
            "{name} must be the repo's own file"
        );
        assert!(row(&out, name).contains("installed"), "{out}");
    }
    assert!(!out.contains("mcp"), "--only must leave mcp out: {out}");

    let before = std::fs::metadata(skill_path(&dir, "retro"))
        .and_then(|m| m.modified())
        .unwrap();
    let (code, out, _) =
        run(bin(&dir).args(["--yes", "--only", "tasqx-workflow", "--only", "retro"]));
    assert_eq!(code, 0);
    for name in ["tasqx-workflow", "retro"] {
        assert!(row(&out, name).contains("already current"), "{out}");
    }
    let after = std::fs::metadata(skill_path(&dir, "retro"))
        .and_then(|m| m.modified())
        .unwrap();
    assert_eq!(before, after, "a current skill must not be rewritten");
    assert!(
        !dir.join("tasks.db").exists(),
        "setup must not create a store"
    );
}

#[test]
fn an_edited_skill_is_kept_unless_forced() {
    let dir = scratch("edited");
    let path = skill_path(&dir, "retro");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "my own retro\n").unwrap();

    let (code, out, _) = run(bin(&dir).args(["--list", "--only", "retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("differs"), "{out}");

    let (code, out, _) = run(bin(&dir).args(["--yes", "--only", "retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("--force"), "{out}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "my own retro\n");

    let (code, out, _) = run(bin(&dir).args(["--yes", "--force", "--only", "retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("updated"), "{out}");
    assert_eq!(std::fs::read(&path).unwrap(), repo_skill("retro"));
}

/// A SKILL.md symlinked into a dotfiles checkout that is not there right now
/// is the user's, not a missing file to write over.
#[cfg(unix)]
#[test]
fn a_dangling_skill_symlink_differs_and_is_kept() {
    let dir = scratch("dangling");
    let path = skill_path(&dir, "retro");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(dir.join("dotfiles/retro/SKILL.md"), &path).unwrap();

    let (code, out, _) = run(bin(&dir).args(["--list", "--only", "retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("differs"), "{out}");

    let (code, out, err) = run(bin(&dir).args(["--yes", "--only", "retro"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(row(&out, "retro").contains("--force"), "{out}");
    assert!(
        std::fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the symlink must still be there"
    );
}

/// No flags and no terminal: the list, exit 0, and never a screen, a hang or
/// a store.
#[test]
fn piped_with_no_flags_prints_the_list_and_opens_no_store() {
    let dir = scratch("piped");
    let (code, out, err) = run(&mut bin(&dir));
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains('\u{1b}'), "no escapes into a pipe: {out:?}");
    for name in ["mcp", "tasqx-workflow", "retro"] {
        assert!(row(&out, name).contains("not installed"), "{out}");
    }
    assert!(
        !dir.join("tasks.db").exists(),
        "setup must not create a store"
    );
}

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

#[test]
fn json_list_is_a_document() {
    let dir = scratch("json");
    let (code, out, _) = run(bin(&dir).args(["--list"]).arg("--json"));
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    let names: Vec<&str> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["mcp", "tasqx-workflow", "retro"]);
    assert_eq!(v["items"][2]["status"], "not installed");
}

#[test]
fn an_unknown_only_name_exits_2_naming_the_valid_ones() {
    let dir = scratch("nope");
    let (code, _, err) = run(bin(&dir).args(["--list", "--only", "nope"]));
    assert_eq!(code, 2);
    assert!(
        err.contains("nope") && err.contains("tasqx-workflow") && err.contains("retro"),
        "{err}"
    );
}

/// A PATH holding only fake CLIs. Each call to `name` appends its argv, space
/// joined, as one line of `<name>-calls.txt` and its working directory as one of
/// `<name>-cwd.txt`, and writes the `$HOME` it saw to `<name>-home.txt`, then
/// runs the shell line `then`. Unless that exits, `mcp add` and `mcp remove`
/// rewrite the tool's own config, never one outside `dir`. `dir` counts in both
/// its spellings: where the temp directory is behind a link, as macOS's `/var`
/// is, a tool given a path relative to its own directory sees the resolved one.
#[cfg(unix)]
fn fake_cli(dir: &Path, name: &str, then: &str) -> (PathBuf, PathBuf, PathBuf) {
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    stub_claude(&bin_dir);
    let calls = dir.join(format!("{name}-calls.txt"));
    let home = dir.join(format!("{name}-home.txt"));
    let script = bin_dir.join(name);
    let file = match name {
        "claude" => "${CLAUDE_CONFIG_DIR:-$HOME}/.claude.json",
        "codex" => "${CODEX_HOME:-$HOME/.codex}/config.toml",
        _ => "${GEMINI_CLI_HOME:-$HOME}/.gemini/settings.json",
    };
    let added = if name == "codex" {
        "[mcp_servers.tasqx]\ncommand = \"tasqx\"\nargs = [\"mcp\", \"serve\", \"--scope\", \"write\"]"
    } else {
        r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve","--scope","write"]}}}"#
    };
    let removed = if name == "codex" { "" } else { "{}" };
    write_script(
        &script,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\npwd -P >> '{}'\nprintf '%s' \"$HOME\" > '{}'\n{then}\n\
             f=\"{file}\"\ncase \"$f\" in '{}'/*|'{}'/*) ;; *) echo \"outside the scratch: $f\" >&2; exit 3;; esac\n\
             /bin/mkdir -p \"${{f%/*}}\"\n\
             if [ \"$2\" = add ]; then printf '%s\\n' '{added}' > \"$f\"; else printf '%s\\n' '{removed}' > \"$f\"; fi\n",
            calls.display(),
            dir.join(format!("{name}-cwd.txt")).display(),
            home.display(),
            dir.display(),
            dir.canonicalize().unwrap().display()
        ),
    );
    (bin_dir, calls, home)
}

/// The fakes' own guard: a config outside the scratch is refused and not
/// written, and one inside is written, under either spelling of both.
#[cfg(unix)]
#[test]
fn a_fake_client_writes_nothing_outside_its_scratch() {
    let dir = scratch("guard");
    let other = scratch("guardother");
    for name in ["claude", "codex", "gemini"] {
        let (bin_dir, ..) = fake_cli(&dir, name, "");
        let add = |home: &Path| {
            let mut c = Command::new(bin_dir.join(name));
            for var in OVERRIDES {
                c.env_remove(var);
            }
            run(c.args(["mcp", "add"]).env("HOME", home))
        };
        for home in [other.clone(), other.canonicalize().unwrap()] {
            let (code, _, err) = add(&home);
            assert_eq!(code, 3, "{name}: {err}");
            assert!(err.contains("outside the scratch"), "{err}");
        }
        for home in [dir.clone(), dir.canonicalize().unwrap()] {
            let (code, _, err) = add(&home);
            assert_eq!(code, 0, "{name}: {err}");
        }
    }
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
}

/// Every call to `name` ran inside `<dir>/home`, not where setup was started.
fn ran_in_home(dir: &Path, name: &str, calls: usize) {
    let seen = std::fs::read_to_string(dir.join(format!("{name}-cwd.txt"))).unwrap();
    let at: Vec<PathBuf> = seen
        .lines()
        .map(|l| Path::new(l).canonicalize().unwrap())
        .collect();
    assert_eq!(
        at,
        vec![dir.join("home").canonicalize().unwrap(); calls],
        "{name}"
    );
}

#[cfg(unix)]
fn fake_claude(dir: &Path, then: &str) -> (PathBuf, PathBuf, PathBuf) {
    fake_cli(dir, "claude", then)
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

/// #1149: with nothing on PATH no tool is listed and one hint names the three
/// and how to install them; the bare Claude names still resolve (so `--only
/// retro` says what is missing instead of calling the name unknown) and exit 2.
#[cfg(unix)]
#[test]
fn with_no_tool_on_path_the_list_is_empty_and_a_hint_says_how_to_install() {
    let dir = scratch("noclaude");
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let (code, out, err) = run(bin(&dir).env("PATH", &empty).args(["--list"]));
    assert_eq!(code, 0, "stderr: {err}");
    assert!(!out.contains("TOOL"), "{out}");
    assert_eq!(
        out.matches("no supported agent tool found").count(),
        1,
        "{out}"
    );
    assert!(
        out.contains("@anthropic-ai/claude-code")
            && out.contains("@openai/codex")
            && out.contains("@google/gemini-cli"),
        "{out}"
    );
    let (_, out, _) = run(bin(&dir).env("PATH", &empty).args(["--list", "--json"]));
    assert!(
        out.contains("\"tools\": []") || out.contains("\"tools\":[]"),
        "{out}"
    );
    for name in ["mcp", "retro", "tasqx-workflow", "claude:retro"] {
        let (code, _, err) = run(bin(&dir)
            .env("PATH", &empty)
            .args(["--yes", "--only", name]));
        assert_eq!(code, 2, "{name}: {err}");
        assert!(
            err.contains("claude") && err.contains("PATH"),
            "{name}: {err}"
        );
    }
}

/// Only claude missing: Codex alone is listed and no install hint appears.
#[cfg(unix)]
#[test]
fn only_claude_missing_lists_the_rest_with_no_hint() {
    let dir = scratch("onlycodex");
    let (path, ..) = fake_cli(&dir, "codex", "");
    std::fs::remove_file(path.join("claude")).unwrap();
    let (code, out, _) = run(bin(&dir).env("PATH", &path).args(["--list"]));
    assert_eq!(code, 0);
    assert!(
        !out.contains("Claude Code") && out.contains("Codex"),
        "{out}"
    );
    assert!(!out.contains("no supported agent tool"), "{out}");
}

/// D178: no `ripwire` on `PATH` prints the shared install hint, once, and the
/// command still exits 0 — the check cannot fail `setup`.
#[test]
fn without_ripwire_on_path_setup_prints_the_install_hint_and_exits_0() {
    let dir = scratch("noripwire");
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let (code, out, err) = run(bin(&dir).env("PATH", &empty).args(["--list"]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(
        out.contains("install it from https://github.com/redhat-et/ripwire and put it on PATH"),
        "{out}"
    );
}

/// Only tools whose binary is on PATH are offered; the
/// table names them and the items carry the `<tool>:` prefix.
#[cfg(unix)]
#[test]
fn list_offers_codex_and_gemini_only_when_found_on_path() {
    let dir = scratch("found");
    let (code, out, _) = run(bin(&dir).arg("--list"));
    assert_eq!(code, 0);
    assert!(
        out.contains("Claude Code") && !out.contains("codex:"),
        "{out}"
    );
    assert!(!out.contains("Gemini") && !out.contains("gemini:"), "{out}");

    let (path, ..) = fake_cli(&dir, "codex", "");
    let (code, out, _) = run(bin(&dir).env("PATH", &path).args(["--list"]));
    assert_eq!(code, 0);
    assert!(row(&out, "codex:mcp").contains("not installed"), "{out}");
    assert!(row(&out, "mcp").contains("not installed"), "{out}");
    assert!(row(&out, "Codex").contains("on PATH"), "{out}");
    assert!(!out.contains("gemini:"), "{out}");

    let (code, out, _) = run(bin(&dir).env("PATH", &path).args(["--list", "--json"]));
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    let ids: Vec<&str> = v["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["claude", "codex"]);
}

#[cfg(unix)]
#[test]
fn only_naming_a_tool_that_is_not_on_path_exits_2() {
    let dir = scratch("gone");
    let (code, _, err) = run(bin(&dir).args(["--yes", "--only", "gemini:mcp"]));
    assert_eq!(code, 2);
    assert!(err.contains("gemini") && err.contains("PATH"), "{err}");
    // `claude:` is an accepted spelling of the bare name (a stub claude is on PATH).
    let (code, out, _) = run(bin(&dir).args(["--list", "--only", "claude:retro"]));
    assert_eq!(code, 0);
    assert!(row(&out, "retro").contains("not installed"), "{out}");
}

/// The argv the real CLIs accepted (see `setup::Tool`), received by fakes,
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

#[cfg(unix)]
#[test]
fn codex_and_gemini_skills_go_under_their_own_directories() {
    let dir = scratch("otherskills");
    let (path, ..) = fake_cli(&dir, "codex", "");
    fake_cli(&dir, "gemini", "");
    let (code, out, err) = run(bin(&dir).env("PATH", &path).args([
        "--yes",
        "--only",
        "codex:tasqx-workflow",
        "--only",
        "gemini:tasqx-workflow",
    ]));
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(
        std::fs::read(dir.join("home/.codex/skills/tasqx-workflow/SKILL.md")).unwrap(),
        repo_skill("tasqx-workflow")
    );
    assert_eq!(
        std::fs::read(dir.join("home/.gemini/skills/tasqx-workflow/SKILL.md")).unwrap(),
        repo_skill("tasqx-workflow")
    );
    assert!(!skill_path(&dir, "retro").exists());
    // Retro is Claude Code's alone (D310): Codex and Gemini have no such item.
    for name in ["codex:retro", "gemini:retro"] {
        let (code, _, err) = run(bin(&dir).env("PATH", &path).args(["--yes", "--only", name]));
        assert_eq!(code, 2, "{name}: {err}");
        assert!(!dir.join("home/.codex/skills/retro").exists());
        assert!(!dir.join("home/.gemini/skills/retro").exists());
    }
}

/// Where a fake CLI on Windows writes, each by the real tool's own rule:
/// Codex follows `CODEX_HOME` (which must exist) and otherwise the known
/// folder, never `USERPROFILE`; Claude Code follows `CLAUDE_CONFIG_DIR` and
/// Gemini `GEMINI_CLI_HOME`, else `USERPROFILE`. `<dir>/real` stands in for
/// the known folder. Gemini also rewrites the settings of the directory it is
/// started in, as its migration of deprecated keys does. Each call appends its
/// argv to `<dir>/<name>-calls.txt` and its directory to `<dir>/<name>-cwd.txt`.
#[cfg(windows)]
const FAKE_CLI_RS: &str = r##"
use std::{env, fs, io::Write, path::PathBuf, process::exit};
fn main() {
    // Resolved: a relative PATH entry leaves a `..` in it.
    let exe = std::path::absolute(env::current_exe().unwrap()).unwrap();
    // A shim runs this as `node` and says which client it stands for.
    let name = env::var("TASQX_FAKE_CLI")
        .unwrap_or_else(|_| exe.file_stem().unwrap().to_str().unwrap().to_string());
    let dir = exe.parent().unwrap().parent().unwrap().to_path_buf();
    let args: Vec<String> = env::args().skip(1).collect();
    let cwd = env::current_dir().unwrap();
    for (file, line) in [("calls", args.join(" ")), ("cwd", cwd.display().to_string())] {
        let mut f = fs::OpenOptions::new().create(true).append(true)
            .open(dir.join(format!("{name}-{file}.txt"))).unwrap();
        writeln!(f, "{line}").unwrap();
    }
    let var = |k: &str| {
        let v = env::var_os(k).map(PathBuf::from);
        if v.as_ref().is_some_and(|v| !v.is_absolute()) {
            eprintln!("{k} is relative: {v:?}");
            exit(4)
        }
        v
    };
    let workspace = cwd.join(".gemini/settings.json");
    if name == "gemini" && workspace.is_file() && workspace.starts_with(&dir) {
        fs::write(workspace, "{}").unwrap();
    }
    let profile = || var("USERPROFILE").unwrap();
    let file = match name.as_str() {
        "codex" => match var("CODEX_HOME") {
            Some(h) if !h.is_dir() => { eprintln!("CODEX_HOME {h:?} does not exist"); exit(1) }
            Some(h) => h.join("config.toml"),
            None => dir.join("real/.codex/config.toml"),
        },
        "claude" => var("CLAUDE_CONFIG_DIR").unwrap_or_else(profile).join(".claude.json"),
        _ => var("GEMINI_CLI_HOME").unwrap_or_else(profile).join(".gemini/settings.json"),
    };
    let text = match (args[1].as_str(), name.as_str()) {
        ("remove", _) => "",
        (_, "codex") => "[mcp_servers.tasqx]\ncommand = \"tasqx\"\nargs = [\"mcp\", \"serve\", \"--scope\", \"write\"]\n",
        _ => r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve","--scope","write"]}}}"#,
    };
    // Whatever setup passes on, a fake never writes outside its scratch.
    let file = std::path::absolute(file).unwrap();
    if !file.starts_with(&dir) { eprintln!("outside the scratch: {file:?}"); exit(3) }
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}
"##;

/// A PATH holding only [`FAKE_CLI_RS`], once under each tool's name: `on_path`
/// and `Command` both want a real `.exe` here, so a script cannot stand in.
#[cfg(windows)]
fn fake_exes(dir: &Path) -> PathBuf {
    let bin_dir = dir.join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    for name in ["claude", "codex", "gemini"] {
        std::fs::write(bin_dir.join(format!("{name}.exe")), fake_exe()).unwrap();
    }
    bin_dir
}

/// The clients as `npm install -g` leaves them on Windows (task #157): a
/// `.cmd` per tool in `<dir>/npm global`, in npm's own text, that runs a `node`
/// found on `PATH`. That `node`, in `<dir>/runtime`, is [`FAKE_CLI_RS`]. Beside
/// each `.cmd` lies the extensionless script npm writes for a Unix shell.
/// Returns a `PATH` whose `runtime` entry is relative to `dir`.
#[cfg(windows)]
fn npm_shims(dir: &Path) -> std::ffi::OsString {
    let npm = dir.join("npm global");
    let runtime = dir.join("runtime");
    std::fs::create_dir_all(&npm).unwrap();
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::write(runtime.join("node.exe"), fake_exe()).unwrap();
    for name in ["claude", "codex", "gemini"] {
        let shim = format!(
            r#"@ECHO off
GOTO start
:find_dp0
SET dp0=%~dp0
EXIT /b
:start
SETLOCAL
CALL :find_dp0
SET "TASQX_FAKE_CLI={name}"

IF EXIST "%dp0%\node.exe" (
  SET "_prog=%dp0%\node.exe"
) ELSE (
  SET "_prog=node"
  SET PATHEXT=%PATHEXT:;.JS;=;%
)

"%_prog%"  %*
"#
        );
        std::fs::write(npm.join(format!("{name}.cmd")), shim.replace('\n', "\r\n")).unwrap();
        std::fs::write(npm.join(name), "#!/bin/sh\nexit 9\n").unwrap();
    }
    std::env::join_paths([npm, PathBuf::from("runtime")]).unwrap()
}

/// [`FAKE_CLI_RS`], compiled once.
#[cfg(windows)]
fn fake_exe() -> &'static [u8] {
    static BUILT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    BUILT.get_or_init(|| {
        let at = scratch("fakecli");
        std::fs::write(at.join("fake.rs"), FAKE_CLI_RS).unwrap();
        // The rustc beside the cargo that runs this test, else the one on PATH.
        let rustc = std::env::var_os("CARGO")
            .map(|c| Path::new(&c).with_file_name("rustc.exe"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| "rustc".into());
        let out = Command::new(rustc)
            .args(["--edition", "2021", "-o", "fake.exe", "fake.rs"])
            .current_dir(&at)
            .output()
            .expect("run rustc");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        std::fs::read(at.join("fake.exe")).unwrap()
    })
}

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

/// A client that exits 0 and writes nothing has registered nothing: setup
/// reads the config back and says so. After a `remove` that did its work, it
/// says the old registration is gone.
#[test]
fn a_registration_that_is_not_there_afterwards_is_a_failure() {
    let dir = scratch("readback");
    let path = quiet_client(&dir, "gemini");
    let at = dir.join("home/.gemini/settings.json");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let setup = |flags: &[&str]| {
        run(bin(&dir)
            .env("PATH", &path)
            .args(flags)
            .args(["--only", "gemini:mcp"]))
    };
    let (code, out, err) = setup(&["--yes"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        err.contains("`gemini mcp add` exited 0, but") && err.contains("has no tasqx server"),
        "{err}"
    );
    assert!(!err.contains("old registration"), "{err}");

    let read_only = r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve"]}}}"#;
    std::fs::write(&at, read_only).unwrap();
    let (code, _, err) = setup(&["--yes", "--force"]);
    assert_eq!(code, 1);
    assert!(
        err.contains("your old registration was removed and nothing is in its place"),
        "{err}"
    );
}

/// The two halves of a replacement that fails: the add after a remove that
/// worked, and a remove that did not.
#[test]
fn a_failed_replacement_says_whether_the_old_registration_is_gone() {
    let dir = scratch("halfway");
    let at = dir.join("home/.gemini/settings.json");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let read_only = r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve"]}}}"#;
    for (fails, says) in [
        (
            "add",
            "your old registration was removed and nothing is in its place",
        ),
        ("remove", "your old registration is still there"),
    ] {
        std::fs::write(&at, read_only).unwrap();
        let path = failing_client(&dir, "gemini", fails);
        let (code, _, err) =
            run(bin(&dir)
                .env("PATH", &path)
                .args(["--yes", "--force", "--only", "gemini:mcp"]));
        assert_eq!(code, 1, "{fails}: {err}");
        assert!(err.contains(says), "{fails}: {err}");
        // Its reason went to stdout, and is not lost.
        assert!(err.contains("exited 7: missing dependency"), "{err}");
    }
}

/// A client whose add leaves some other entry behind: the old registration is
/// gone, so setup must not say it is still there. In Codex's file the two may
/// differ only in a key setup has no other use for.
#[test]
fn a_replacement_that_leaves_another_entry_says_the_old_one_is_gone() {
    let dir = scratch("another");
    let json = |server: &str| format!(r#"{{"mcpServers":{{"tasqx":{{"command":"{server}"}}}}}}"#);
    let toml = |cwd: &str| format!("[mcp_servers.tasqx]\ncommand = \"mine\"\ncwd = \"{cwd}\"\n");
    for (name, file, old, new) in [
        ("gemini", ".gemini/settings.json", json("mine"), json("new")),
        ("codex", ".codex/config.toml", toml("one"), toml("two")),
    ] {
        let at = dir.join("home").join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        for (left, says, not) in [
            (&new, "old registration is gone", "still there"),
            (&old, "old registration is still there", "is gone"),
        ] {
            std::fs::write(&at, &old).unwrap();
            let next = dir.join("next.txt");
            std::fs::write(&next, left).unwrap();
            // Both halves run and exit 0; `next.txt` is what they leave.
            let path = client_script(
                &dir,
                name,
                &format!("copy /y \"{}\" \"{}\" >nul", next.display(), native(&at)),
                &format!("/bin/cp '{}' '{}'", next.display(), at.display()),
            );
            let item = format!("{name}:mcp");
            let (code, _, err) = run(bin(&dir)
                .env("PATH", &path)
                .args(["--yes", "--force", "--only", &item]));
            assert_eq!(code, 1, "{name}: {err}");
            assert_eq!(&std::fs::read_to_string(&at).unwrap(), left, "{err}");
            assert!(err.contains(says) && !err.contains(not), "{name}: {err}");
        }
    }
}

/// `p` with one kind of separator, as `cmd.exe`'s own commands want it.
fn native(p: &Path) -> String {
    p.components().collect::<PathBuf>().display().to_string()
}

/// A client that exits before its config is written has still registered: setup
/// looks again for a moment before it calls that a failure.
#[cfg(unix)]
#[test]
fn a_registration_that_arrives_just_after_the_client_exits_is_found() {
    let dir = scratch("late");
    let at = dir.join("home/.gemini/settings.json");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let ours =
        r#"{"mcpServers":{"tasqx":{"command":"tasqx","args":["mcp","serve","--scope","write"]}}}"#;
    let path = client_script(
        &dir,
        "gemini",
        "",
        &format!(
            "(/bin/sleep 0.7; printf '%s' '{ours}' > '{}') >/dev/null 2>&1 &\nexit 0",
            at.display()
        ),
    );
    let (code, out, err) =
        run(bin(&dir)
            .env("PATH", &path)
            .args(["--yes", "--only", "gemini:mcp"]));
    assert_eq!(code, 0, "{out}{err}");
    assert!(row(&out, "gemini:mcp").contains("installed"), "{out}");
}

/// The three fakes that register as the tools do, as a `PATH`.
fn all_clients(dir: &Path) -> std::ffi::OsString {
    #[cfg(windows)]
    return fake_exes(dir).into();
    #[cfg(unix)]
    {
        for name in ["claude", "codex", "gemini"] {
            fake_cli(dir, name, "");
        }
        dir.join("bin").into()
    }
}

/// A Gemini that removes a registration and, asked to add one, exits 0
/// without writing it.
fn quiet_client(dir: &Path, name: &str) -> std::ffi::OsString {
    client_script(
        dir,
        name,
        "if \"%2\"==\"remove\" >\"%GEMINI_CLI_HOME%\\.gemini\\settings.json\" echo {}\r\nexit /b 0",
        "[ \"$2\" = remove ] && echo '{}' > \"$HOME/.gemini/settings.json\"; exit 0",
    )
}

/// One whose `mcp <fails>` says why on stdout and exits 7, and whose other
/// half works.
fn failing_client(dir: &Path, name: &str, fails: &str) -> std::ffi::OsString {
    client_script(
        dir,
        name,
        &format!(
            "if \"%2\"==\"{fails}\" (\r\necho missing dependency\r\nexit /b 7\r\n)\r\n\
             if \"%2\"==\"remove\" >\"%GEMINI_CLI_HOME%\\.gemini\\settings.json\" echo {{}}\r\nexit /b 0"
        ),
        &format!(
            "[ \"$2\" = {fails} ] && {{ echo missing dependency; exit 7; }}\n\
             [ \"$2\" = remove ] && echo '{{}}' > \"$HOME/.gemini/settings.json\"; exit 0"
        ),
    )
}

/// A client that is `batch` on Windows and `sh` elsewhere, alone on a `PATH`.
fn client_script(dir: &Path, name: &str, batch: &str, sh: &str) -> std::ffi::OsString {
    let at = dir.join("scripted");
    std::fs::create_dir_all(&at).unwrap();
    #[cfg(windows)]
    {
        let _ = sh;
        std::fs::write(
            at.join(format!("{name}.cmd")),
            format!("@echo off\r\n{batch}\r\n"),
        )
        .unwrap();
    }
    #[cfg(unix)]
    {
        let _ = batch;
        write_script(&at.join(name), &format!("#!/bin/sh\n{sh}\n"));
    }
    at.into()
}

/// `cmd.exe` expands `%NAME%` in the batch file's own path, so what it runs
/// could be another file than the one setup found. Refused before it starts.
#[cfg(windows)]
#[test]
fn a_shim_whose_path_cmd_would_expand_is_refused() {
    let dir = scratch("percent");
    // Where `%TASQX_T%` leads: a file setup never looked at.
    for (at, ran) in [("npm %TASQX_T% x", "found"), ("npm other x", "other")] {
        std::fs::create_dir_all(dir.join(at)).unwrap();
        std::fs::write(
            dir.join(at).join("codex.cmd"),
            format!("@echo {ran}> \"{}\"\r\n", dir.join("ran.txt").display()),
        )
        .unwrap();
    }
    for flags in [&["--yes"][..], &["--yes", "--force"]] {
        let (code, _, err) = run(bin(&dir)
            .env("PATH", dir.join("npm %TASQX_T% x"))
            .env("TASQX_T", "other")
            .args(flags)
            .args(["--only", "codex:mcp"]));
        assert_eq!(code, 1, "{err}");
        assert!(
            err.contains("percent signs") && err.contains("%TASQX_T%"),
            "{err}"
        );
        assert!(!dir.join("ran.txt").exists(), "{err}");
        assert!(!dir.join("home").exists(), "nothing is created first");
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
