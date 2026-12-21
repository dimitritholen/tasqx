//! Renamed files, removed symbols, and files that give no verdict.

use super::refs::MAX_REFS;
use super::verify::{ignored_top_level, verify_refs, RefRoot, RefStatus, SYMBOL_SCAN_CAP};

/// A temp git checkout named `proj`, with `src/live.rs`.
fn fixture_repo(tag: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir()
        .join(format!("tasqx-verify-{tag}-{}", std::process::id()))
        .join("proj");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/new_name.rs"), "fn x() {}").unwrap();
    std::fs::write(
        root.join("src/live.rs"),
        "pub fn kept_fn() {}\nfn kept_fn_two() {}",
    )
    .unwrap();
    root
}

/// D235's fixtures: a renamed file is flagged, an existing one passes,
/// a removed function in a file that still exists is flagged, and a doc
/// with nothing to check is `unverifiable`, never a bare ok.
#[test]
fn verify_refs_flags_renamed_files_and_removed_symbols() {
    let root = fixture_repo("refs");
    let rr = RefRoot::at(&root.join("src")).expect("a toplevel");
    assert_eq!(rr.toplevel(), root.as_path());
    let top = Some(&rr);
    let check = |source: Option<&str>, body: &str| verify_refs(source, body, Some("proj"), top);

    let renamed = check(None, "lives in `src/old_name.rs`");
    assert_eq!(renamed.status, RefStatus::MissingPath);
    assert_eq!(renamed.stale_refs, vec!["src/old_name.rs".to_string()]);

    let fine = check(None, "lives in `src/live.rs::kept_fn`");
    assert_eq!(fine.status, RefStatus::Ok);
    assert!(fine.stale_refs.is_empty());

    // `kept_fn` is a word-boundary match: `removed` must not be found
    // inside `kept_fn_two` or anywhere else.
    let removed = check(None, "calls `src/live.rs::removed` and `src/live.rs::kept`");
    assert_eq!(removed.status, RefStatus::MissingSymbol);
    assert_eq!(
        removed.stale_refs,
        vec![
            "src/live.rs::removed".to_string(),
            "src/live.rs::kept".to_string()
        ]
    );

    // Every `::` segment must be there: `Engine::open` is gone when
    // `Engine` is, although another type's `open` survives.
    std::fs::write(
        root.join("src/engine.rs"),
        "struct Other;\nimpl Other { fn open() {} }",
    )
    .unwrap();
    let gone = check(None, "`src/engine.rs::Engine::open()`");
    assert_eq!(gone.status, RefStatus::MissingSymbol);
    assert_eq!(
        gone.stale_refs,
        vec!["src/engine.rs::Engine::open".to_string()]
    );
    // The limit, by design: segments are matched apart, so with both
    // words still in the file the moved method is not flagged.
    std::fs::write(
        root.join("src/engine.rs"),
        "struct Engine;\nstruct Other;\nimpl Other { fn open() {} }",
    )
    .unwrap();
    let rr2 = RefRoot::at(&root).unwrap();
    let limit = verify_refs(
        None,
        "`src/engine.rs::Engine::open`",
        Some("proj"),
        Some(&rr2),
    );
    assert_eq!(limit.status, RefStatus::Ok);

    // A missing path outranks a missing symbol.
    let both = check(None, "`src/live.rs::removed` `src/gone.rs`");
    assert_eq!(both.status, RefStatus::MissingPath);

    // Nothing to check: no refs, only refs whose first segment is
    // absent, another repo's source or project, a global doc naming no
    // repo at all, or no toplevel.
    for (source, body, project, root) in [
        (None, "no refs here", Some("proj"), top),
        (None, "`origin/main` `lib.rs`", Some("proj"), top),
        (Some("otherrepo/src/live.rs"), "", Some("proj"), top),
        (None, "`src/gone.rs`", Some("otherrepo"), top),
        (None, "`src/gone.rs`", None, top),
        (None, "`src/gone.rs`", Some("proj"), None),
    ] {
        let got = verify_refs(source, body, project, root);
        assert_eq!(got.status, RefStatus::Unverifiable, "{source:?} {body:?}");
        assert!(got.stale_refs.is_empty());
    }
    // A ref with no extension whose first segment exists IS checked.
    assert_eq!(check(None, "`src/gone`").status, RefStatus::MissingPath);
    // An extensionless D203 source is checked as a path.
    // An extensionless D203 source that exists is checked as a path; one
    // that is absent is a key, not a file: no verdict for it, and the doc
    // is judged by its body refs.
    std::fs::write(root.join("Dockerfile"), "FROM scratch").unwrap();
    assert_eq!(check(Some("proj/Dockerfile"), "").status, RefStatus::Ok);
    let key = check(Some("proj/ORC-01/intake"), "");
    assert_eq!(key.status, RefStatus::Unverifiable);
    let key = check(Some("proj/ORC-01/intake"), "`src/gone.rs`");
    assert_eq!(key.stale_refs, vec!["src/gone.rs".to_string()]);
    // With a known extension an absent source is still a renamed file.
    assert_eq!(
        check(Some("proj/GONE.md"), "").stale_refs,
        vec!["GONE.md".to_string()]
    );
    // A build artifact the root .gitignore ignores gets no verdict, even
    // with its directory present: a fresh checkout would not have it.
    std::fs::create_dir_all(root.join("target")).unwrap();
    std::fs::write(
        root.join(".gitignore"),
        "# build\n/target\nnode_modules/\n*.log\n",
    )
    .unwrap();
    let ignoring = RefRoot::at(&root).unwrap();
    let artifact = verify_refs(None, "`target/debug/tasqx`", Some("proj"), Some(&ignoring));
    assert_eq!(artifact.status, RefStatus::Unverifiable);
    assert_eq!(
        ignored_top_level("# c\n/target\nnode_modules/\n!keep\n*.log\na/b\n"),
        vec!["target".to_string(), "node_modules".to_string()]
    );
    // DESIGN.md's crate-relative "Where" style names no top-level
    // segment, so it is skipped, not cried missing; a real path beside
    // it still is checked.
    let crate_relative = "`engine/memory.rs`, `tui/settings.rs`";
    assert_eq!(check(None, crate_relative).status, RefStatus::Unverifiable);
    let mixed = check(None, &format!("{crate_relative} `src/gone.rs`"));
    assert_eq!(mixed.stale_refs, vec!["src/gone.rs".to_string()]);
    // The doc's own source is toplevel-relative by construction: a
    // renamed root-level file is flagged although its segment is gone.
    let source = check(Some("proj/GONE.md"), "");
    assert_eq!(source.stale_refs, vec!["GONE.md".to_string()]);
    // A source naming this repo is checked even for a global doc, and
    // outranks a project naming another.
    let sourced = verify_refs(Some("proj/src/live.rs"), "", None, top);
    assert_eq!(sourced.status, RefStatus::Ok);
    let sourced = verify_refs(Some("proj/src/live.rs"), "", Some("otherrepo"), top);
    assert_eq!(sourced.status, RefStatus::Ok);

    // MAX_REFS counts checked refs only: twenty skipped branch names
    // before a real missing path do not hide it, and the cap holds.
    let branches: String = (0..20).map(|i| format!("`origin/b{i}` ")).collect();
    let got = check(None, &format!("{branches}`src/gone.rs`"));
    assert_eq!(got.stale_refs, vec!["src/gone.rs".to_string()]);
    let many: String = (0..30).map(|i| format!("`src/f{i}.rs` ")).collect();
    assert_eq!(check(None, &many).stale_refs.len(), MAX_REFS);
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
}

/// D235: a symbol is looked for only in a regular file under the scan
/// cap. A directory, a FIFO or a file past the cap is present-unverified,
/// never missing, and the FIFO is never opened (a read would block).
#[test]
fn a_symbol_in_a_non_regular_or_oversized_file_is_never_missing() {
    let root = fixture_repo("sym");
    std::fs::create_dir_all(root.join("src/dir.rs")).unwrap();
    let big = root.join("src/big.rs");
    let mut text = "x".repeat(SYMBOL_SCAN_CAP as usize);
    text.push_str("\nfn absent_fn() {}");
    std::fs::write(&big, text).unwrap();
    let rr = RefRoot::at(&root).unwrap();
    let check = |body: &str| verify_refs(None, body, Some("proj"), Some(&rr));
    assert_eq!(check("`src/big.rs::nowhere_fn`").status, RefStatus::Ok);
    assert_eq!(check("`src/dir.rs::nowhere_fn`").status, RefStatus::Ok);
    #[cfg(unix)]
    {
        let made = std::process::Command::new("mkfifo")
            .arg(root.join("src/pipe.rs"))
            .status()
            .is_ok_and(|s| s.success());
        if made {
            assert_eq!(check("`src/pipe.rs::nowhere_fn`").status, RefStatus::Ok);
        }
    }
    // The control: a regular small file without the symbol is missing.
    assert_eq!(
        check("`src/live.rs::nowhere_fn`").status,
        RefStatus::MissingSymbol
    );
    // One root reads each file once, however many docs and symbols cite
    // it: three docs over `src/live.rs` add one read to the one above.
    let before = rr.reads.get();
    for body in [
        "`src/live.rs::kept_fn`",
        "`src/live.rs::kept_fn_two` `src/live.rs::gone_fn`",
        "`src/live.rs::kept_fn`",
    ] {
        check(body);
    }
    assert_eq!(rr.reads.get(), before, "src/live.rs was already read");
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
}
