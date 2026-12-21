//! What `setup` offers, how it lists that and which `--only` names it takes.

#[cfg(unix)]
use super::support::fake_cli;
use super::support::{bin, row, run};
use crate::common::scratch;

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
