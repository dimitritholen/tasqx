//! A doc that names code or a file that has since changed is said to be stale.

use super::support::{bin, fresh_config_dir};

/// #2332/D235: `memory verify` reports each doc against the code it cites in
/// the git toplevel of the working directory: a renamed file is
/// `missing_path`, a removed function in a file that is still there is
/// `missing_symbol`, a doc whose citations hold is `ok`, and a doc with
/// nothing to check is `unverifiable`, never ok. A report: exit 0 when stale.
#[test]
fn memory_verify_flags_renamed_files_and_removed_functions() {
    let dir = fresh_config_dir("memory-verify");
    let base = std::env::temp_dir().join(format!("tasqx-reg-memory-verify-{}", std::process::id()));
    // The checkout's name is the project its docs are scoped to (D218, D235).
    let repo = base.join("verifyrepo");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(repo.join("src")).expect("create src");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("src/new_name.rs"), "fn moved() {}").expect("write");
    std::fs::write(repo.join("src/live.rs"), "pub fn kept() {}").expect("write");
    let run = |args: &[&str]| {
        bin("memory-verify", &dir)
            .current_dir(repo.join("src"))
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["init", "verifyrepo"]).status.success());
    let add = |title: &str, body: &str| {
        let out = run(&[
            "--json",
            "memory",
            "add",
            title,
            body,
            "--project",
            "verifyrepo",
        ]);
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        v["id"].as_str().expect("an id").to_string()
    };
    let renamed = add("renamed", "lives in `src/old_name.rs`");
    let fine = add("fine", "lives in `src/live.rs::kept`");
    let removed = add("removed", "calls `src/live.rs::dropped_fn`");
    let plain = add("plain", "no code cited here");
    // A global doc names no repo, so it is never checked against this one.
    let out = run(&["--json", "memory", "add", "global", "in `src/old_name.rs`"]);
    let global: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let global = global["id"].as_str().expect("an id").to_string();

    let out = run(&["--json", "memory", "verify"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let status = |id: &str| {
        v["docs"]
            .as_array()
            .expect("docs")
            .iter()
            .find(|d| d["id"] == id)
            .map(|d| (d["status"].clone(), d["stale_refs"].clone()))
            .unwrap_or_else(|| panic!("{id} not reported: {v}"))
    };
    use serde_json::json;
    assert_eq!(
        status(&renamed),
        (json!("missing_path"), json!(["src/old_name.rs"]))
    );
    assert_eq!(status(&fine), (json!("ok"), json!([])));
    assert_eq!(
        status(&removed),
        (json!("missing_symbol"), json!(["src/live.rs::dropped_fn"]))
    );
    assert_eq!(status(&plain), (json!("unverifiable"), json!([])));
    assert_eq!(status(&global), (json!("unverifiable"), json!([])));

    // One doc by id, as text: the status and the failing ref are named.
    let out = run(&["memory", "verify", &renamed]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("missing_path") && text.contains("src/old_name.rs"),
        "{text}"
    );

    // `memory show` and `memory search` say so in text too, checked in the
    // directory they run from; a doc whose citations hold says nothing.
    for args in [
        vec!["memory", "show", renamed.as_str()],
        vec!["memory", "search", "renamed", "--mode", "lexical"],
    ] {
        let out = run(&args);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("stale: src/old_name.rs"), "{args:?}: {text}");
    }
    let out = run(&["memory", "show", &fine]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!text.contains("stale:"), "{text}");
    let _ = std::fs::remove_dir_all(&base);
}

/// #790/D180: `memory search` marks a doc hit `stale` once its origin file has
/// moved on since it was imported — no `memory import --refresh` run, the
/// case a reader has no other way to notice. Nothing prints before the edit.
#[test]
fn memory_search_prints_the_stale_word_after_an_edit_and_not_before() {
    let dir = fresh_config_dir("memory-search-stale");
    // Not `...-stale-...`: since #972/D203 the repo's directory name leads
    // the doc's source, which the hit prints, so a "stale" in it would match.
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-search-edited-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    let file = repo.join("docs").join("a.md");
    std::fs::write(
        &file,
        "# Deploy runbook\n\nRun the smoke tests before the deploy.",
    )
    .expect("write doc");

    // Wide enough for the source column, where `stale` rides: the
    // directory-led source (#972/D203) of a temp repo no longer fits 80.
    let run = |args: &[&str]| {
        bin("memory-search-stale", &dir)
            .current_dir(&repo)
            .env("COLUMNS", "160")
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = run(&["memory", "search", "deploy"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        out.status.success() && !text.contains("stale"),
        "an untouched file must not print stale: {text}"
    );

    std::fs::write(
        &file,
        "# Deploy runbook\n\nRun the smoke tests before the deploy, twice now.",
    )
    .expect("edit the file on disk, without running memory import --refresh");

    let out = run(&["memory", "search", "deploy"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        text.contains("stale"),
        "the file moved on and the search hit must say so: {text}"
    );

    let _ = std::fs::remove_dir_all(&repo);
}
