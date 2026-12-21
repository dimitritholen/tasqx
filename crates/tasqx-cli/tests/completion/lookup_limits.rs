//! What cuts a store lookup short: the escape hatch and the time budget.

use super::support::{
    candidates, complete_bash_in, seeded, seeded_values, BUDGET, GENEROUS, SEEDED_PROJECT, SEP, VAR,
};
use crate::common;
use std::process::Command;

/// The escape hatch, end to end: with `$TASQX_NO_COMPLETE_LOOKUP` set, the same
/// callback against the same seeded store offers no ids — and still offers the
/// structure, because turning the value lookups off must not turn completion
/// off.
///
/// The second half is the one worth having. A short-circuit that also killed
/// flag and subcommand completion would be a far worse trade than the one the
/// variable advertises, and nothing else in the suite would notice.
#[test]
fn the_escape_hatch_turns_off_values_and_leaves_the_structure() {
    let (db, socket) = seeded("no-lookup");

    let mut c = Command::new(common::tasqx_exe());
    let out = c
        .env(VAR, "bash")
        .env(BUDGET, GENEROUS)
        .env("TASQX_DB", &db)
        .env("TASQX_SOCK", &socket)
        .env("TASQX_NO_COMPLETE_LOOKUP", "1")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .env("_CLAP_IFS", SEP.to_string())
        .args(["--", "tasqx", "done", ""])
        .output()
        .expect("run the callback with lookups disabled");
    assert_eq!(out.status.code(), Some(0));
    assert!(
        candidates(&out).iter().all(|c| c != "1"),
        "$TASQX_NO_COMPLETE_LOOKUP left the store lookup running, got {:?}",
        candidates(&out)
    );

    let mut c = Command::new(common::tasqx_exe());
    let structural = c
        .env(VAR, "bash")
        .env(BUDGET, GENEROUS)
        .env("TASQX_DB", &db)
        .env("TASQX_SOCK", &socket)
        .env("TASQX_NO_COMPLETE_LOOKUP", "1")
        .env("_CLAP_COMPLETE_INDEX", "1")
        .env("_CLAP_IFS", SEP.to_string())
        .args(["--", "tasqx", "lis"])
        .output()
        .expect("run a structural callback with lookups disabled");
    assert!(
        candidates(&structural).iter().any(|c| c == "list"),
        "the escape hatch must disable VALUE lookups only, got {:?}",
        candidates(&structural)
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// [`BUDGET`] is honoured, in both directions, against one store and one set of
/// words.
///
/// Without this, [`BUDGET`] could stop being read — renamed, dropped in a
/// refactor of `lookup`, parsed into the wrong unit — and nothing here would
/// say so. The suite would simply go back to racing the machine it runs on, and
/// the failure that returns is the one this variable was added for: a lookup
/// that overruns prints zero candidates at exit 0, so the first evidence would
/// again be an unreproducible `got []` on somebody else's runner.
///
/// The narrow half asks for **zero** milliseconds rather than a small number,
/// and the difference is the whole reason this test is not itself a stopwatch:
/// `lookup` refuses to even start the worker on a zero budget (#683), so the
/// empty answer is a property of the code rather than of how fast the disk
/// was. A `recv_timeout` of zero on its own is not enough — a worker that
/// opens the store and sends before the main thread reaches the timeout wins
/// that race regardless of the duration — which is why the check has to come
/// before the spawn rather than living in the wait. A one-millisecond budget
/// would assert that an open is slower than a millisecond, which is a thing
/// about the machine.
///
/// # What it cannot see
///
/// The UNIT. Measured, not assumed: swapping `from_millis` for `from_secs` in
/// `budget()` leaves this test green, because zero is zero in every unit and a
/// widened budget only gets wider. Catching that needs an assertion about how
/// long something took, which is the stopwatch this variable exists to get out
/// of the suite, so it is named here rather than bought at that price. The two
/// drifts it does catch were both watched fail: the call site reverting to the
/// constant, and a `> 0` filter swallowing the starved half.
#[test]
fn the_lookup_budget_is_honoured_and_its_absence_is_what_prints_nothing() {
    let (db, socket) = seeded_values("budget");
    let words = ["tasqx", "add", "x", "--project", ""];

    let mut c = Command::new(common::tasqx_exe());
    let starved = c
        .env(VAR, "bash")
        .env(BUDGET, "0")
        .env("TASQX_DB", &db)
        .env("TASQX_SOCK", &socket)
        .env("_CLAP_COMPLETE_INDEX", "4")
        .env("_CLAP_IFS", SEP.to_string())
        .arg("--")
        .args(words)
        .output()
        .expect("run the callback on a budget of nothing");
    assert_eq!(
        starved.status.code(),
        Some(0),
        "a blown budget is not an error and must never be spelled as one"
    );
    assert!(
        starved.stderr.is_empty(),
        "a blown budget must stay off the user's command line, got {:?}",
        String::from_utf8_lossy(&starved.stderr)
    );
    assert!(
        !candidates(&starved).iter().any(|c| c == SEEDED_PROJECT),
        "a zero budget cannot have reached the store, got {:?}",
        candidates(&starved)
    );

    // The same call the rest of this suite makes, so the assertion above is
    // shown to be about the budget and not about the fixture.
    assert!(
        complete_bash_in(&db, &socket, 4, &words)
            .iter()
            .any(|c| c == SEEDED_PROJECT),
        "the widened budget must reach the same store the starved one could not"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}
