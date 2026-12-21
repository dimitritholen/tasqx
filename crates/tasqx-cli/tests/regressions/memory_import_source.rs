//! How `memory import` spells the source of a doc, so one file is one doc.

use super::support::{bin, dir_name, fresh_config_dir};

/// #784/D179: `docs/`, `./docs/`, the absolute path and `../docs` (run from a
/// subdirectory) all name the same folder, so an import from any of them
/// lands the SAME doc — `source` is stored relative to the git toplevel, not
/// spelled the way the caller typed the path.
#[test]
fn memory_import_source_is_relative_to_the_git_toplevel_from_any_starting_directory() {
    let dir = fresh_config_dir("memory-import-source-git");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-source-git-repo-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("docs").join("a.md"), "# A\n\nbody").expect("write doc");
    // A sibling of `docs`, not nested inside it: `../docs` from a directory
    // UNDER `docs` would resolve to `docs/docs`, not back to `docs` itself.
    let sub = repo.join("sub");
    std::fs::create_dir_all(&sub).expect("create sub");
    let abs_docs = repo.join("docs");

    let run = |args: &[&str], cwd: &std::path::Path| {
        bin("memory-import-source-git", &dir)
            .current_dir(cwd)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let abs_str = abs_docs.to_str().expect("utf-8 path").to_string();
    for (args, cwd) in [
        (vec!["memory", "import", "docs"], repo.as_path()),
        (vec!["memory", "import", "./docs"], repo.as_path()),
        (vec!["memory", "import", abs_str.as_str()], repo.as_path()),
        (vec!["memory", "import", "../docs"], sub.as_path()),
    ] {
        let out = run(&args, cwd);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let list = run(&["--json", "memory", "list"], &repo);
    assert!(list.status.success());
    let v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(
        v["count"], 1,
        "one doc for one file, however the path was spelled: {v}"
    );
    // #972/D203: led by the toplevel's directory name.
    assert_eq!(
        v["docs"][0]["source"],
        format!("{}/docs/a.md", dir_name(&repo))
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// #784: outside a git work tree, `source` falls back to the path relative to
/// the current directory — led by that directory's name (#972/D203).
#[test]
fn memory_import_source_outside_a_git_tree_is_relative_to_cwd() {
    let dir = fresh_config_dir("memory-import-source-nogit");
    let base = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-source-nogit-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("notes")).expect("create notes dir");
    std::fs::write(base.join("notes").join("n.md"), "# N\n\nbody").expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-source-nogit", &dir)
            .current_dir(&base)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["memory", "import", "notes"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let list = run(&["--json", "memory", "list"]);
    assert!(list.status.success());
    let v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(v["count"], 1, "{v}");
    assert_eq!(
        v["docs"][0]["source"],
        format!("{}/notes/n.md", dir_name(&base))
    );

    let _ = std::fs::remove_dir_all(&base);
}

/// #784: a doc already holding an older spelling of a file this import just
/// landed under the new spelling is named in a `note:` line (and under
/// `--json`, `superseded`) — never removed, since only a person can confirm
/// it really is the same file.
#[test]
fn memory_import_notes_an_older_spelling_of_the_same_file_without_removing_it() {
    let dir = fresh_config_dir("memory-import-source-note");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-source-note-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("docs").join("a.md"), "# A\n\nbody").expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-source-note", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    // Plant a doc under the spelling a pre-#784 import would have stored for
    // `./docs`.
    let planted = run(&[
        "--json",
        "memory",
        "add",
        "Old A",
        "old body",
        "--source",
        "./docs/a.md",
    ]);
    assert!(
        planted.status.success(),
        "{}",
        String::from_utf8_lossy(&planted.stderr)
    );
    let planted_v: serde_json::Value = serde_json::from_slice(&planted.stdout).expect("json");
    let old_id = planted_v["id"].as_str().expect("planted id").to_string();

    let out = run(&["--json", "memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let superseded = v["superseded"].as_array().expect("superseded array");
    assert_eq!(superseded.len(), 1, "{v}");
    assert_eq!(superseded[0]["id"], old_id);
    assert_eq!(superseded[0]["source"], "./docs/a.md");
    assert_eq!(
        superseded[0]["matches"][0],
        format!("{}/docs/a.md", dir_name(&repo))
    );
    // #972: planted by `memory add`, so no file is recorded for it — a hint,
    // not a claim that it is the same file.
    assert_eq!(superseded[0]["same_file"], false);

    let text_out = run(&["memory", "import", "docs"]);
    assert!(text_out.status.success());
    let stdout = String::from_utf8_lossy(&text_out.stdout);
    assert!(
        stdout.contains("if it is an older key of"),
        "expected a note about the old source, got: {stdout}"
    );

    // Nothing was deleted.
    let show = run(&["--json", "memory", "show", &old_id]);
    assert!(
        show.status.success(),
        "the old doc must still exist: {}",
        String::from_utf8_lossy(&show.stderr)
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// #797: `import_source` canonicalises (D179), so a directory holding a real
/// file and a symlink pointing at it computes the SAME `source` for both —
/// and `memory.import` refuses a batch with a duplicated source outright
/// (D174). `memory_docs_from_path` dedupes before the batch is built, so the
/// import still succeeds, with one doc under the real file's spelling.
#[test]
#[cfg(unix)]
fn memory_import_collapses_a_symlink_alias_to_one_doc() {
    let dir = fresh_config_dir("memory-import-symlink-alias");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-symlink-alias-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("docs").join("a.md"), "# A\n\nbody").expect("write doc");
    std::os::unix::fs::symlink(
        repo.join("docs").join("a.md"),
        repo.join("docs").join("alias.md"),
    )
    .expect("create symlink");

    let run = |args: &[&str]| {
        bin("memory-import-symlink-alias", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["--json", "memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(
        v["imported"], 1,
        "the alias must not count as a second doc: {v}"
    );

    let list = run(&["--json", "memory", "list"]);
    assert!(list.status.success());
    let list_v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(list_v["count"], 1, "{list_v}");
    assert_eq!(
        list_v["docs"][0]["source"],
        format!("{}/docs/a.md", dir_name(&repo))
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// #798 (Qodo, PR #116): the sorted-first entry used to win a group and name
/// every later entry an alias — backwards when the ALIAS name sorts before
/// the real file's (`a.md` before `z.md`), because the note then named the
/// real file as the one skipped. A non-symlink entry now wins regardless of
/// sort order, and `--json` carries the skip structurally under
/// `aliases_skipped` — always present, empty when nothing collapsed — so a
/// caller that never reads the text still sees it.
#[test]
#[cfg(unix)]
fn memory_import_alias_that_sorts_first_still_loses_to_the_real_file() {
    let dir = fresh_config_dir("memory-import-symlink-alias-sorts-first");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-symlink-alias-sorts-first-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("docs").join("z.md"), "# Z\n\nbody").expect("write doc");
    std::os::unix::fs::symlink(
        repo.join("docs").join("z.md"),
        repo.join("docs").join("a.md"),
    )
    .expect("create symlink");

    let run = |args: &[&str]| {
        bin("memory-import-symlink-alias-sorts-first", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["--json", "memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(
        v["imported"], 1,
        "the alias must not count as a second doc: {v}"
    );
    assert_eq!(
        v["aliases_skipped"],
        serde_json::json!([{
            "source": format!("{}/docs/z.md", dir_name(&repo)),
            "via": ["docs/a.md"]
        }]),
        "the alias, not the real file, must be named as skipped: {v}"
    );

    let list = run(&["--json", "memory", "list"]);
    assert!(list.status.success());
    let list_v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(list_v["count"], 1, "{list_v}");
    assert_eq!(
        list_v["docs"][0]["source"],
        format!("{}/docs/z.md", dir_name(&repo)),
        "the real file must win, not the alias that sorted first: {list_v}"
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// A folder `elsewhere` holding `n.md`, beside the directory `tasqx` runs in,
/// both outside a git work tree, and a runner that answers `--json` output.
#[cfg(windows)]
fn elsewhere(tag: &'static str) -> (std::path::PathBuf, impl Fn(&[&str]) -> serde_json::Value) {
    let dir = fresh_config_dir(tag);
    let folder = dir.join("elsewhere");
    let cwd = dir.join("cwd");
    std::fs::create_dir_all(&folder).expect("create folder");
    std::fs::create_dir_all(&cwd).expect("create cwd");
    std::fs::write(folder.join("n.md"), "# N\n\nbody").expect("write doc");
    let run = move |args: &[&str]| {
        let out = bin(tag, &dir)
            .current_dir(&cwd)
            .args(args)
            .output()
            .expect("run tasqx");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("json")
    };
    (folder, run)
}

/// Task #219: a folder outside the current one and outside a git work tree is
/// keyed on its absolute path, without the `//?/` that `canonicalize` puts
/// before it on Windows.
#[test]
#[cfg(windows)]
fn memory_import_source_of_a_folder_elsewhere_is_a_plain_absolute_path() {
    let (_, run) = elsewhere("memory-import-source-elsewhere");
    run(&["--json", "memory", "import", "../elsewhere"]);
    let list = run(&["--json", "memory", "list"]);
    let source = list["docs"][0]["source"].as_str().expect("source");
    assert_eq!(source.get(1..3), Some(":/"), "{source}");
    assert!(source.ends_with("/elsewhere/n.md"), "{source}");
}

/// D340: a store an older build filled holds `//?/` before the path, and the
/// origin file. The next import of the same folder is that doc, not a second
/// one, and leaves its source alone until the text changes.
#[test]
#[cfg(windows)]
fn memory_import_finds_the_doc_an_older_build_stored_under_the_verbatim_path() {
    let (folder, run) = elsewhere("memory-import-source-verbatim");
    let first = run(&["--json", "memory", "import", "../elsewhere"]);
    let id = first["docs"][0]["id"].as_str().expect("id");
    let plain = first["docs"][0]["source"].as_str().expect("source");
    let old = format!("//?/{plain}");
    run(&["--json", "memory", "update", id, "--source", &old]);

    let again = run(&["--json", "memory", "import", "../elsewhere"]);
    assert_eq!(again["unchanged"], 1, "{again}");
    let none = serde_json::json!([]);
    assert_eq!(again.get("superseded").unwrap_or(&none), &none, "{again}");
    assert_eq!(
        run(&["--json", "memory", "list"])["docs"][0]["source"],
        old.as_str()
    );

    std::fs::write(folder.join("n.md"), "# N\n\nedited").expect("edit doc");
    let edited = run(&["--json", "memory", "import", "../elsewhere"]);
    assert_eq!(edited["docs"][0]["id"], id, "{edited}");
    let list = run(&["--json", "memory", "list"]);
    assert_eq!(list["count"], 1, "{list}");
    assert_eq!(list["docs"][0]["source"], plain, "{list}");
}
