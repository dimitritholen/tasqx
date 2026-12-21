//! Where `docs` writes its page and how it opens a browser.

use crate::docs::open::{browser_candidates, docs_default_path, spawn_first};

// ---- docs (the user guide) ----------------------------------------------

/// THE headless guarantee, at the seam where it is decided: with no launcher
/// on the box, `spawn_first` must *report* failure rather than panicking or
/// hanging — which is what lets `run_docs` degrade to a printed path and
/// exit 0. Asserting this on a real machine is otherwise impossible: every
/// platform we support ships a launcher, and on Windows `cmd.exe` resolves
/// from System32 even with an empty PATH, so "no browser" cannot be staged
/// by manipulating the environment. It has to be injected.
#[test]
fn a_missing_browser_is_reported_not_fatal() {
    let bogus = vec![(
        "tasqx-no-such-launcher-9f3a1c".to_string(),
        vec!["/tmp/guide.html".to_string()],
    )];
    let err = spawn_first(&bogus).expect_err("a nonexistent launcher cannot spawn");
    assert!(
        err.contains("tasqx-no-such-launcher-9f3a1c"),
        "the error should name the launcher it tried, got: {err}"
    );
}

/// Fallbacks are tried in order: an earlier miss must not abort the walk, or a
/// Linux box without `xdg-open` would never reach `gio`.
#[test]
fn a_later_launcher_still_wins_after_an_earlier_miss() {
    // A real, harmless program is the last candidate; the first cannot exist.
    let real = if cfg!(windows) { "cmd" } else { "true" };
    let args: Vec<String> = if cfg!(windows) {
        vec!["/C".into(), "exit".into()]
    } else {
        vec![]
    };
    let candidates = vec![
        ("tasqx-no-such-launcher-9f3a1c".to_string(), vec![]),
        (real.to_string(), args),
    ];
    assert!(
        spawn_first(&candidates).is_ok(),
        "the walk must continue past a launcher that does not exist"
    );
}

/// Every platform must offer at least one launcher, and each must carry the
/// file path — a candidate list that forgot the path would open a blank
/// browser and look like a content bug.
#[test]
fn browser_candidates_exist_and_carry_the_path() {
    let path = std::path::PathBuf::from("/tmp/tasqx-guide.html");
    let cands = browser_candidates(&path);
    assert!(
        !cands.is_empty(),
        "this platform has no browser launcher at all"
    );
    for (bin, args) in &cands {
        assert!(!bin.is_empty(), "empty launcher name");
        assert!(
            args.iter().any(|a| a.contains("tasqx-guide.html")),
            "launcher `{bin}` never receives the file path: {args:?}"
        );
    }
}

/// The default path must be stable across runs (so `docs` does not litter)
/// and must actually be an HTML file (so a browser renders rather than
/// downloads).
#[test]
fn docs_default_path_is_stable_and_html() {
    let a = docs_default_path().expect("a test machine has a home directory");
    let b = docs_default_path().expect("a test machine has a home directory");
    assert_eq!(a, b, "the default path must not vary between invocations");
    assert_eq!(a.extension().and_then(|e| e.to_str()), Some("html"));
}

/// The default guide lands in the user's OWN cache directory, never in the
/// shared system temp dir.
///
/// It used to be `$TMPDIR/tasqx-docs/tasqx-guide-<ver>.html` — a fully
/// predictable name inside a world-writable directory. Any other local
/// account could pre-create `tasqx-docs/` (owned by them, non-sticky, so
/// `fs.protected_symlinks` does not apply) holding a symlink at that name,
/// and the victim's next `tasqx docs` would truncate whatever it pointed
/// at: `create_dir_all` succeeds on a directory it does not own and
/// `fs::write` follows symlinks. Same setup at mode 0755 wedges every other
/// user's `tasqx docs` on EACCES forever.
#[test]
fn docs_default_path_is_under_the_user_cache_dir() {
    let cache = directories::ProjectDirs::from("dev", "tasqx", "tasqx")
        .expect("a test machine has a home directory")
        .cache_dir()
        .to_path_buf();
    let p = docs_default_path().expect("a test machine has a home directory");
    assert!(
        p.starts_with(&cache),
        "the guide must live under {}, got {}",
        cache.display(),
        p.display()
    );
    // Guarded, because a machine may legitimately point XDG_CACHE_HOME into
    // $TMPDIR; what must never happen is the path landing there while the
    // cache dir is somewhere else.
    let tmp = std::env::temp_dir();
    if !cache.starts_with(&tmp) {
        assert!(
            !p.starts_with(&tmp),
            "the guide must not be written into the shared temp dir: {}",
            p.display()
        );
    }
}
