//! What `memory import` writes: project scope, origin file, replacement, rerun and
//! `--refresh`.

use super::support::{bin, dir_name, fresh_config_dir};

/// #657/#640: `memory import --project` scopes every doc the batch lands, so
/// an executor with no MCP tools (the CLI-only path #640 found) can land its
/// own repo docs scoped instead of unscoped and invisible to a
/// project-filtered list. Naming a DIFFERENT project on a re-import MOVES the
/// scope there (D168) — the engine's own `project` semantics are exercised in
/// `tests/memory.rs`; this is the CLI plumbing that reaches them.
#[test]
fn memory_import_project_scopes_the_batch_and_a_reimport_moves_it() {
    let dir = fresh_config_dir("memory-import-project");
    let src = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-project-src-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&src);
    std::fs::create_dir_all(&src).expect("create source dir");
    std::fs::write(src.join("runbook.md"), "# Runbook\n\nDeploy on Monday.").expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-project", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    for proj in ["ledger", "other"] {
        let out = run(&["init", proj]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let out = run(&[
        "--json",
        "memory",
        "import",
        src.to_str().expect("utf-8 path"),
        "--project",
        "ledger",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let list = run(&["--json", "memory", "list", "--project", "ledger"]);
    assert!(list.status.success());
    let v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(v["count"], 1, "the import landed in the named project: {v}");

    // A re-import naming a different project moves the doc's scope, since
    // import replaces by source (D168) — a caller who names one has an
    // opinion the batch is stating.
    let out = run(&[
        "--json",
        "memory",
        "import",
        src.to_str().expect("utf-8 path"),
        "--project",
        "other",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let moved_out = run(&["--json", "memory", "list", "--project", "ledger"]);
    let v: serde_json::Value = serde_json::from_slice(&moved_out.stdout).expect("json");
    assert_eq!(v["count"], 0, "the doc moved out of ledger: {v}");
    let moved_in = run(&["--json", "memory", "list", "--project", "other"]);
    let v: serde_json::Value = serde_json::from_slice(&moved_in.stdout).expect("json");
    assert_eq!(v["count"], 1, "and into other: {v}");

    let _ = std::fs::remove_dir_all(&src);
}

/// #972/D203: every repo's `README.md` used to share the key `README.md`, so
/// importing a second repo's silently replaced the first's (seen on a real
/// store, 2026-10-01). The key now leads with the repo's directory name: two
/// repos land two docs, and re-importing one replaces exactly that one —
/// named in the text and under `--json`'s `replaced_docs`. Two CLONES under
/// one directory name still share a key, and there the stored origin file
/// refuses the replace with `conflict`.
#[test]
fn memory_import_keeps_two_repos_readmes_apart_and_names_what_it_replaces() {
    let dir = fresh_config_dir("memory-import-two-repos");
    let base = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-two-repos-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    for (name, title) in [
        ("alpha", "Alpha"),
        ("beta", "Beta"),
        ("clone/alpha", "Clone"),
    ] {
        let repo = base.join(name);
        std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
        std::fs::write(repo.join("README.md"), format!("# {title}\n\nbody")).expect("write");
    }
    let run = |args: &[&str]| {
        bin("memory-import-two-repos", &dir)
            .current_dir(&base)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let import = |rel: &str| run(&["--json", "memory", "import", rel]);

    for rel in ["alpha/README.md", "beta/README.md"] {
        let out = import(rel);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        assert_eq!(v["replaced"], 0, "a second repo must not replace: {v}");
        assert_eq!(v["replaced_docs"], serde_json::json!([]), "{v}");
    }
    let list = run(&["--json", "memory", "list"]);
    let listed: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(listed["count"], 2, "two repos, two docs: {listed}");
    let alpha_id = listed["docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["source"] == "alpha/README.md")
        .expect("alpha's doc")["id"]
        .clone();

    std::fs::write(base.join("alpha").join("README.md"), "# Alpha v2\n\nbody").expect("edit");
    let out = import("alpha/README.md");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(
        v["replaced_docs"],
        serde_json::json!([{
            "id": alpha_id,
            "source": "alpha/README.md",
            "previous_title": "Alpha"
        }]),
        "{v}"
    );
    std::fs::write(base.join("alpha").join("README.md"), "# Alpha v3\n\nbody").expect("edit");
    let text = run(&["memory", "import", "alpha/README.md"]);
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        stdout.contains("alpha/README.md") && stdout.contains("Alpha v2"),
        "the text must name the replaced doc and its old title: {stdout}"
    );

    // A second clone also named `alpha`: same key, different file.
    let out = run(&["memory", "import", "clone/alpha/README.md"]);
    assert_eq!(
        out.status.code(),
        Some(5),
        "a replace from another file is a conflict: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(alpha_id.as_str().unwrap()),
        "the refusal names the doc: {stderr}"
    );
    let after = run(&["--json", "memory", "show", alpha_id.as_str().unwrap()]);
    let doc: serde_json::Value = serde_json::from_slice(&after.stdout).expect("json");
    assert_eq!(doc["title"], "Alpha v3", "the refused import wrote nothing");

    let _ = std::fs::remove_dir_all(&base);
}

/// #86/D221: re-running `memory import` over files nobody edited is a no-op:
/// the summary says `unchanged`, names nothing as replaced, and `--json`
/// carries the count. An edited file still replaces.
#[test]
fn memory_import_rerun_over_unedited_files_reports_unchanged() {
    let dir = fresh_config_dir("memory-import-unchanged");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-unchanged-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    for (n, t) in [("a", "A"), ("b", "B")] {
        std::fs::write(
            repo.join("docs").join(format!("{n}.md")),
            format!("# {t}\n\nbody"),
        )
        .expect("write doc");
    }
    let run = |args: &[&str]| {
        bin("memory-import-unchanged", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["memory", "import", "docs"]).status.success());

    let out = run(&["memory", "import", "docs"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("2 unchanged"), "{stdout}");
    assert!(!stdout.contains("replaced"), "{stdout}");
    let v: serde_json::Value =
        serde_json::from_slice(&run(&["--json", "memory", "import", "docs"]).stdout).expect("json");
    assert_eq!(v["unchanged"], 2, "{v}");
    assert_eq!(v["replaced"], 0, "{v}");

    std::fs::write(repo.join("docs").join("a.md"), "# A\n\nedited").expect("edit");
    let stdout = String::from_utf8_lossy(&run(&["memory", "import", "docs"]).stdout).to_string();
    assert!(stdout.contains("1 replaced, 1 unchanged"), "{stdout}");
    let _ = std::fs::remove_dir_all(&repo);
}

/// #788/D180: `memory import` records which file each doc came from and what
/// it looked like — the ABSOLUTE path (`source` stays the git-relative
/// spelling D179 made it), the file's size in bytes and its mtime — so a
/// later check can tell whether the file has changed since.
#[test]
fn memory_import_records_the_origin_file_of_every_doc_it_lands() {
    let dir = fresh_config_dir("memory-import-origin");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-origin-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    let file = repo.join("docs").join("a.md");
    let text = "# A\n\nbody";
    std::fs::write(&file, text).expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-origin", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    // Relative, from inside the repo: `origin_path` must still come back
    // absolute, which is the whole difference from `source`.
    let out = run(&["memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let list = run(&["--json", "memory", "list"]);
    let listed: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    let id = listed["docs"][0]["id"].as_str().expect("an id").to_string();
    let show = run(&["--json", "memory", "show", &id]);
    assert!(
        show.status.success(),
        "{}",
        String::from_utf8_lossy(&show.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&show.stdout).expect("json");

    assert_eq!(
        doc["source"],
        format!("{}/docs/a.md", dir_name(&repo)),
        "{doc}"
    );
    let origin_path = doc["origin_path"].as_str().expect("an origin_path");
    assert!(
        std::path::Path::new(origin_path).is_absolute(),
        "origin_path must be absolute, got {origin_path:?}"
    );
    assert!(
        origin_path.ends_with("a.md"),
        "origin_path must name the file, got {origin_path:?}"
    );
    assert_eq!(
        doc["origin_size"],
        serde_json::json!(text.len()),
        "origin_size is the file's length on disk: {doc}"
    );
    let mtime = doc["origin_mtime"].as_i64().expect("an origin_mtime");
    assert!(mtime > 0, "an mtime in unix seconds, got {mtime}");

    let _ = std::fs::remove_dir_all(&repo);
}

/// #789: `memory import --refresh` is the other half of what recording an
/// origin file was for (D180). It takes no path — the store says which files
/// it read — re-reads the ones that changed, NAMES the ones that are gone
/// without removing their docs, and exits 0 either way, because a refresh in
/// a script must not fail over a file somebody moved.
#[test]
fn memory_import_refresh_re_reads_an_edited_file_and_names_a_deleted_one() {
    let dir = fresh_config_dir("memory-import-refresh");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-refresh-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    let edited = repo.join("docs").join("edited.md");
    let doomed = repo.join("docs").join("doomed.md");
    let steady = repo.join("docs").join("steady.md");
    std::fs::write(&edited, "# Edited\n\nbefore").expect("write doc");
    std::fs::write(&doomed, "# Doomed\n\nstill here").expect("write doc");
    std::fs::write(&steady, "# Steady\n\nunchanged").expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-refresh", &dir)
            .current_dir(&repo)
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

    std::fs::write(&edited, "# Edited\n\nafter, and longer than before").expect("edit one");
    std::fs::remove_file(&doomed).expect("delete one");

    let out = run(&["memory", "import", "--refresh"]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(
        out.status.code(),
        Some(0),
        "a missing file is a report, not a failure: {text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains(&format!("refreshed {}/docs/edited.md", dir_name(&repo))),
        "the edited file must be named as refreshed: {text}"
    );
    assert!(
        text.contains("docs/doomed.md") && text.contains("is gone"),
        "the deleted file must be named: {text}"
    );
    assert!(
        text.contains("3 checked, 1 refreshed, 1 unchanged, 1 missing"),
        "the summary must account for all three docs: {text}"
    );

    // The doc whose file vanished is still there, with the text it had.
    let list = run(&["--json", "memory", "list"]);
    let listed: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(
        listed["total"], 3,
        "nothing may have been deleted: {listed}"
    );

    let _ = std::fs::remove_dir_all(&repo);
}
