//! `memory add`, `list`, `show` and `update` on one doc.

use super::support::{bin, fresh_config_dir};

/// D121: off a terminal, `memory list` is a table: one line per doc, the id
/// on the same line as the title it names, under a header and a summary.
///
/// It was three lines per doc: the title with its source in parentheses, a
/// snippet with frontmatter and markdown leaking into it, and a whole line for
/// the id, closed by `N doc(s) of M`. Every row had the same weight, and a
/// reader who grepped for a title got a line without the id `memory show`
/// needs.
#[test]
fn memory_list_off_a_terminal_is_one_line_per_doc() {
    let dir = fresh_config_dir("memory-plain");
    let run = |args: &[&str]| {
        bin("memory-plain", &dir)
            .env("COLUMNS", "120")
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let add = |title: &str, body: &str| {
        let out = run(&["--json", "memory", "add", "--", title, body]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        v["id"].as_str().expect("an id").to_string()
    };
    let first = add(
        "Deploy checklist",
        "---\nname: deploy\n---\nRun the smoke tests.",
    );
    let second = add("Release notes style", "Write them for users.");

    let out = run(&["memory", "list"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].contains("2 docs"), "no summary line: {text}");
    let header = lines
        .iter()
        .position(|l| l.contains("TITLE") && l.contains("ID"))
        .unwrap_or_else(|| panic!("no header: {text}"));
    for (title, id) in [
        ("Deploy checklist", &first),
        ("Release notes style", &second),
    ] {
        let row = lines[header + 1..]
            .iter()
            .find(|l| l.contains(title))
            .unwrap_or_else(|| panic!("no row for {title}: {text}"));
        assert!(
            row.contains(id.as_str()),
            "the id is not on the row: {row:?}"
        );
    }
    assert_eq!(
        lines.len(),
        header + 3,
        "one line per doc and nothing more: {text}"
    );
    assert!(!text.contains("doc(s)"), "the old trailer: {text}");
    assert!(!text.contains("---"), "frontmatter leaked: {text}");
}

/// `memory show`'s doc path ran the body through `render::san`, whose control
/// filter treats `\n` as a control byte and drops it right along with an
/// escape sequence — so a stored runbook came back as one unbroken line while
/// `memory show --json` still carried the same body with every newline in
/// place (#195, D71: `memory.get` promises the doc back whole, and `memory add
/// --help` promises the body stored verbatim).
#[test]
fn memory_show_prints_the_body_with_its_newlines_intact() {
    let dir = fresh_config_dir("memory-show-nl");
    let body = "# Runbook\n\nDeploys go through the blue-green pipeline.\n\n- step one\n- step two";

    let add = bin("memory-show-nl", &dir)
        .args(["memory", "add", "Runbook", body])
        .output()
        .expect("run memory add");
    assert!(
        add.status.success(),
        "memory add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );
    let stdout = String::from_utf8_lossy(&add.stdout);
    let id = stdout
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("expected `Stored <id>  ·  <title>`, got: {stdout}"))
        .to_string();

    let show = bin("memory-show-nl", &dir)
        .args(["memory", "show", &id])
        .output()
        .expect("run memory show");
    assert!(
        show.status.success(),
        "memory show failed: {}",
        String::from_utf8_lossy(&show.stderr)
    );
    let shown = String::from_utf8_lossy(&show.stdout);
    assert!(
        shown.contains(body),
        "memory show must print the body verbatim, newlines included; got:\n{shown}"
    );
}

/// D156: past `STANDING_SOFT_CAP` standing docs in one scope `memory.add`
/// answers with a `hint`, and the plain text output has to say so too — the
/// first cut printed only `Stored <id> · <title>`, so only `--json` callers
/// ever learned the scope was overfull (PR #46 review).
#[test]
fn memory_add_prints_the_soft_cap_hint_once_a_scope_is_overfull() {
    let dir = fresh_config_dir("memory-standing-hint");
    let cap = tasqx_core::engine::STANDING_SOFT_CAP;
    let mut outputs = Vec::new();
    for i in 0..=cap {
        let out = bin("memory-standing-hint", &dir)
            .args(["memory", "add", "--standing", &format!("rule {i}"), "body"])
            .output()
            .expect("run memory add --standing");
        assert!(
            out.status.success(),
            "add {i} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        outputs.push(String::from_utf8_lossy(&out.stdout).to_string());
    }
    let at_cap = &outputs[cap - 1];
    assert!(
        at_cap.starts_with("Stored ") && !at_cap.contains("soft cap"),
        "the add that reaches the cap is still a plain `Stored` line: {at_cap}"
    );
    let over = &outputs[cap];
    assert!(
        over.starts_with("Stored ") && over.contains("soft cap"),
        "the add past the cap must print the engine's hint under the `Stored` line: {over}"
    );
}

/// D249: the engine's `warnings` on a standing doc with a title over 120
/// bytes reach the plain text of both `memory add` and `memory update`, not
/// only `--json`; a short title prints none.
#[test]
fn memory_add_and_update_print_the_standing_title_warning() {
    let dir = fresh_config_dir("memory-title-warning");
    let long = "x".repeat(tasqx_core::engine::STANDING_TITLE_MAX + 1);
    let run = |args: &[&str]| {
        let out = bin("memory-title-warning", &dir)
            .args(args)
            .output()
            .expect("run memory");
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let short = run(&["memory", "add", "--standing", "short rule", "body"]);
    assert!(!short.contains("bytes"), "{short}");
    let id = short
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .expect("Stored <id>")
        .to_string();

    let added = run(&["memory", "add", "--standing", &long, "body"]);
    assert!(added.contains("-byte limit"), "add must print it: {added}");

    let updated = run(&["memory", "update", &id, "--title", &long]);
    assert!(
        updated.contains("-byte limit"),
        "update must print it: {updated}"
    );
    let ok = run(&["memory", "update", &id, "--title", "short again"]);
    assert!(!ok.contains("bytes"), "{ok}");
}

/// #229 item 7: the CLI, the API and MCP each name this operation
/// differently — `memory show` (CLI), `memory.get` (`core.capabilities`),
/// `tasqx_get_memory` (MCP) — while every other verb keeps one name across
/// the three (`show`/`task.get`/`tasqx_get_task`). `memory get`, the name a
/// reader learns from the API or MCP, was not even an alias.
#[test]
fn memory_get_is_an_alias_of_memory_show() {
    let dir = fresh_config_dir("memory-get-alias");
    let add = bin("memory-get-alias", &dir)
        .args(["memory", "add", "T", "B"])
        .output()
        .expect("run memory add");
    let stdout = String::from_utf8_lossy(&add.stdout).to_string();
    let id = stdout
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("expected `Stored <id>  ·  <title>`, got: {stdout}"))
        .to_string();

    let show = bin("memory-get-alias", &dir)
        .args(["memory", "show", &id])
        .output()
        .expect("run memory show");
    let get = bin("memory-get-alias", &dir)
        .args(["memory", "get", &id])
        .output()
        .expect("run memory get");
    assert!(
        get.status.success(),
        "`memory get` must be an alias of `memory show`, got: {}",
        String::from_utf8_lossy(&get.stderr)
    );
    assert_eq!(
        show.stdout, get.stdout,
        "`memory get` and `memory show` must produce identical output"
    );
}

/// `memory update` printed `(rev 0)` unconditionally: `Engine::memory_update`
/// answers the bumped revision under the key `_rev` (matching `memory.get`
/// and `memory.search`), but the CLI's format string read `result["rev"]`,
/// a key that is never present, so `.unwrap_or(0)` silently papered over the
/// miss every single call. Two updates in a row must print two different
/// revs — `1` then `2` — not `0` twice.
#[test]
fn memory_update_prints_the_actual_bumped_rev_not_a_hardcoded_zero() {
    let dir = fresh_config_dir("memory-update-rev-text");
    let add = bin("memory-update-rev-text", &dir)
        .args(["memory", "add", "T", "v1"])
        .output()
        .expect("run memory add");
    let stdout = String::from_utf8_lossy(&add.stdout).to_string();
    let id = stdout
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("expected `Stored <id>  ·  <title>`, got: {stdout}"))
        .to_string();

    let update1 = bin("memory-update-rev-text", &dir)
        .args(["memory", "update", &id, "--body", "v2"])
        .output()
        .expect("run memory update");
    assert!(
        update1.status.success(),
        "memory update failed: {}",
        String::from_utf8_lossy(&update1.stderr)
    );
    let text1 = String::from_utf8_lossy(&update1.stdout).to_string();
    assert!(
        text1.contains("(rev 1)"),
        "first update must report the doc at rev 1, got: {text1}"
    );

    let update2 = bin("memory-update-rev-text", &dir)
        .args(["memory", "update", &id, "--body", "v3"])
        .output()
        .expect("run memory update");
    let text2 = String::from_utf8_lossy(&update2.stdout).to_string();
    assert!(
        text2.contains("(rev 2)"),
        "second update must report the doc at rev 2, not stuck at 0: {text2}"
    );
}

/// #4202/D251: `memory update --no-project` clears the scope, and clap refuses
/// it beside `--project`.
#[test]
fn memory_update_no_project_clears_the_scope_and_conflicts_with_project() {
    let dir = fresh_config_dir("memory-update-no-project");
    let run = |args: &[&str]| {
        bin("memory-update-no-project", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["init", "ledger"]).status.success());
    let add = run(&["memory", "add", "T", "v1", "--project", "ledger"]);
    let stdout = String::from_utf8_lossy(&add.stdout).to_string();
    let id = stdout
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("expected `Stored <id>`, got: {stdout}"))
        .to_string();

    let both = run(&[
        "memory",
        "update",
        &id,
        "--no-project",
        "--project",
        "ledger",
    ]);
    assert!(!both.status.success());
    assert!(
        String::from_utf8_lossy(&both.stderr).contains("cannot be used with"),
        "{}",
        String::from_utf8_lossy(&both.stderr)
    );

    let out = run(&["memory", "update", &id, "--no-project", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let shown = run(&["memory", "show", &id, "--json"]);
    let doc: serde_json::Value = serde_json::from_slice(&shown.stdout).expect("json");
    assert!(doc["project"].is_null(), "{doc}");
}
