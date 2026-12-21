//! The scratch config dir, store and command every module here runs on, and the
//! tests that hold that fixture itself.

use crate::common;
#[cfg(unix)]
use crate::common::StubDaemon;
use std::path::PathBuf;
use std::process::Command;

pub(super) fn fresh_config_dir(tag: &str) -> PathBuf {
    let p = common::scratch(&format!("reg-{tag}"));
    let _ = std::fs::remove_file(db_path(tag));
    p
}

pub(super) fn bin(tag: &str, dir: &std::path::Path) -> Command {
    common::bin(dir, &db_path(tag))
}

pub(super) fn db_path(tag: &str) -> PathBuf {
    let mut db = std::env::temp_dir();
    db.push(format!("tasqx-reg-{tag}-{}.db", std::process::id()));
    db
}

/// `bin()` must be daemon-proof, or most of this suite is a lottery.
///
/// The config dir and `TASQX_DB` above only isolate the IN-PROCESS engine.
/// `open_backend` prefers a reachable daemon, and the remote path never looks
/// at `TASQX_DB` — so with a daemon on the default socket (the tool's own
/// recommended mode) every `init`, `add` and `import` in this suite wrote into
/// the developer's live store, and the assertions afterwards judged that store
/// instead of the fixture's. `json_contract.rs` and `required_strings.rs`
/// already pass `--no-daemon` for exactly this reason; this suite did not.
///
/// Asserted as an observable outcome rather than by inspecting the argv, so it
/// keeps biting whatever spelling the isolation is eventually written in.
#[cfg(unix)]
#[test]
fn the_fixture_ignores_a_reachable_daemon() {
    let dir = fresh_config_dir("stub-daemon");
    let db = db_path("stub-daemon");
    let _ = std::fs::remove_file(&db);
    let stub = StubDaemon::start("stub-daemon");

    let out = bin("stub-daemon", &dir)
        .env("TASQX_SOCK", &stub.addr)
        .args(["init", "Kelder"])
        .output()
        .expect("run init");

    assert!(
        out.status.success(),
        "`init` must not route to the daemon: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        db.exists(),
        "the project went somewhere other than the fixture's own store at {}",
        db.display()
    );
}

/// The fixture hands out a CLEAN store, not merely a clean config dir.
///
/// Both names carry the pid and nothing used to delete the `.db`, so a run
/// that left `tasqx-reg-<tag>-<pid>.db` behind poisoned the next run drawing
/// the same pid: `init work` answered `conflict: project already exists` and
/// four tests failed on their fixture rather than on their subject. It is not
/// reproducible on demand — that is exactly why it needs a test that does not
/// depend on reproducing it. Calling the fixture twice in one process is the
/// same condition without the coincidence.
#[test]
fn the_fixture_hands_out_a_clean_store_even_after_a_previous_run_left_one() {
    let init = |dir: &std::path::Path| {
        bin("fixture-reuse", dir)
            .args(["init", "work"])
            .output()
            .expect("run tasqx")
    };

    let dir = fresh_config_dir("fixture-reuse");
    assert!(init(&dir).status.success(), "the first run creates `work`");
    assert!(
        db_path("fixture-reuse").exists(),
        "the premise: the first run leaves a store behind"
    );

    // A second run, same tag, same pid — which is exactly what a recycled pid
    // looks like from inside the fixture.
    let dir = fresh_config_dir("fixture-reuse");
    let second = init(&dir);
    assert!(
        second.status.success(),
        "the fixture handed back the previous run's store: {}",
        String::from_utf8_lossy(&second.stderr)
    );
}

/// The last component of `p`, the name #972/D203 puts at the head of every
/// imported doc's `source`.
pub(super) fn dir_name(p: &std::path::Path) -> String {
    p.file_name()
        .expect("a named directory")
        .to_string_lossy()
        .into_owned()
}
