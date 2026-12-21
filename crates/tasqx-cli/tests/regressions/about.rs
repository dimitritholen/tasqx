//! What the binary says about itself: version, store path and notices.

use super::support::fresh_config_dir;
use crate::common;
use std::process::Command;

/// `tasqx --version` printed `0.1.0` from a binary six bug-fixes behind HEAD.
///
/// Found by using the tool: an installed `~/.cargo/bin/tasqx` was two commits
/// stale, and `--version` reported the same string as a build from HEAD because
/// nothing bumps `CARGO_PKG_VERSION` between releases. Only the file's mtime
/// gave it away. `build.rs` now stamps the commit in, so the question is
/// answerable from the binary alone.
///
/// The assertion compares against the real repository rather than against
/// another constant in this crate — a version string checked against a version
/// string would prove only that two copies agree. The `-dirty` suffix is
/// deliberately NOT asserted: cargo re-runs `build.rs` when `.git` moves, not
/// when an unstaged edit appears, so the suffix can legitimately lag. The
/// commit id cannot, and it is the half that answers the staleness question.
#[test]
fn version_names_the_commit_it_was_built_from() {
    let out = common::bin_isolated()
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);

    assert!(
        s.contains(env!("CARGO_PKG_VERSION")),
        "the crate version must survive: {s}"
    );
    assert!(
        s.trim() != format!("tasqx {}", env!("CARGO_PKG_VERSION")),
        "a bare crate version is the bug: {s}"
    );

    match Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
    {
        Ok(g) if g.status.success() => {
            let sha = String::from_utf8_lossy(&g.stdout).trim().to_string();
            assert!(
                s.contains(&sha),
                "must name the actual HEAD commit {sha}: {s}"
            );
        }
        // No git, no checkout: `unknown` is the honest answer and the build
        // must still have produced a binary rather than failing outright.
        _ => assert!(
            s.contains("unknown"),
            "without git the id must be `unknown`: {s}"
        ),
    }
}

/// `tasqx about` names the store it WOULD open, and authors nothing.
///
/// Asserted against the FILESYSTEM, and with `$TASQX_DB` pointed at a path
/// whose PARENT DOES NOT EXIST. That shape is the whole test: the only thing
/// `db_path` adds over `db_path_read_only` is `create_dir_all(parent)`, so a
/// fixture whose parent already exists cannot tell the two apart, and a guard
/// written against that shape passes while the binary authors a directory.
/// `tests/completion/store_untouched.rs` documents the same trap, measured: the
/// mutation was applied, confirmed on disk, and the test stayed green.
///
/// `HOME` and `TASQX_CONFIG_DIR` are redirected into the fixture as well, so a
/// resolution that ignored `$TASQX_DB` entirely would land inside the watched
/// directory rather than in the real one on this machine.
#[test]
fn about_names_the_store_without_creating_it() {
    let dir = fresh_config_dir("about-creates-nothing");
    let db = dir.join("never-run").join("tasks.db");
    let out = common::raw_bin(&dir, &db)
        .env("HOME", &dir)
        .arg("about")
        .output()
        .expect("run tasqx about");
    assert!(out.status.success(), "`about` must not fail: {out:?}");
    let screen = String::from_utf8_lossy(&out.stdout);
    assert!(
        screen.contains(&db.to_string_lossy().into_owned()),
        "the screen must name the store it would open:\n{screen}"
    );
    let left: Vec<String> = std::fs::read_dir(&dir)
        .expect("the fixture directory")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        left.is_empty(),
        "`about` authored {left:?} under a store that was never run"
    );
}

/// D196 compiles a third-party model into the binary, and an installer that
/// copies only the binary leaves the archive's NOTICE behind: the notices
/// have to be printable from the binary itself, byte for byte the file.
#[test]
fn about_notices_prints_the_compiled_in_notice() {
    let dir = fresh_config_dir("about-notices");
    let out = common::raw_bin(&dir, &dir.join("tasks.db"))
        .env("HOME", &dir)
        .args(["about", "--notices"])
        .output()
        .expect("run tasqx about --notices");
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).expect("utf-8");
    let notice = include_str!("../../../../NOTICE");
    assert_eq!(text.trim_end(), notice.trim_end());
    assert!(text.contains("potion-base-8M") && text.contains("Apache License"));
}
