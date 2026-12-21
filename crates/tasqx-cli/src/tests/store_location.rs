//! What the CLI says about which store it works on.

use std::path::PathBuf;

use serde_json::Value;

use crate::backend::{ambient_socket_note, store_location, Bypassed};

/// The store path and the routing decision both drive every write and, until
/// now, appeared on no read surface — the invisible-field failure DESIGN.md
/// has already recorded six times (`remind`, `estimate`, the dependency
/// JOINs, `default_project`, `tracked_seconds`, `blocked`). `config path`
/// answered for `config.toml` and nothing answered for the store.
#[test]
fn store_location_names_the_file_when_the_command_runs_in_process() {
    let (json, text) = store_location(
        None,
        None,
        false,
        None,
        Ok(PathBuf::from("/home/u/.local/tasqx/tasks.db")),
    );
    assert_eq!(json["backend"], "local");
    assert_eq!(json["routing"], "local");
    assert_eq!(json["path"], "/home/u/.local/tasqx/tasks.db");
    assert!(
        text.contains("/home/u/.local/tasqx/tasks.db"),
        "the human line must name the file being written: {text}"
    );
}

/// D204 case 2: a default-socket daemon on another store was passed over
/// for `$TASQX_DB`, and `config store` names both the file in use and the
/// daemon it did not use.
#[test]
fn store_location_names_the_daemon_it_passed_over_for_tasqx_db() {
    let bypassed = Bypassed {
        socket: "/run/user/1000/tasqx/tasqx.sock".into(),
        store: Some("/home/u/.local/tasqx/tasks.db".into()),
    };
    let (json, text) = store_location(
        None,
        None,
        true,
        Some(&bypassed),
        Ok(PathBuf::from("/tmp/scratch.db")),
    );
    assert_eq!(json["backend"], "local");
    assert_eq!(json["routing"], "local_tasqx_db_differs");
    assert_eq!(json["path"], "/tmp/scratch.db");
    assert_eq!(
        json["bypassed_daemon"]["store"],
        "/home/u/.local/tasqx/tasks.db"
    );
    assert!(
        text.contains("/tmp/scratch.db")
            && text.contains("/run/user/1000/tasqx/tasqx.sock")
            && text.contains("/home/u/.local/tasqx/tasks.db"),
        "name the file in use and the daemon passed over: {text}"
    );
}

/// The one that matters. Before D204 a correct `TASQX_DB` was silently
/// not in effect whenever a daemon was listening — on 2026-07-25 an agent
/// set a scratch store, a daemon answered, and the writes landed in the
/// user's live store with exit 0. Now a routed command with `$TASQX_DB`
/// set reached a daemon on that very file, and the report says so.
#[test]
fn store_location_says_tasqx_db_names_the_daemons_store_when_a_daemon_answers() {
    let (json, text) = store_location(
        Some("/run/user/1000/tasqx/tasqx.sock"),
        Some("/home/u/.local/tasqx/tasks.db"),
        true,
        None,
        Ok(PathBuf::from("/tmp/scratch.db")),
    );
    assert_eq!(json["backend"], "daemon");
    assert_eq!(json["routing"], "daemon_same_store");
    assert_eq!(json["socket"], "/run/user/1000/tasqx/tasqx.sock");
    assert!(
        text.contains("/run/user/1000/tasqx/tasqx.sock"),
        "name the socket actually being written through: {text}"
    );
    assert!(
        text.contains("$TASQX_DB names this same store"),
        "say which D204 branch applied: {text}"
    );
    // D74: the daemon's own file IS named — the caller asked the daemon,
    // which is not the guess D47 forbade.
    assert_eq!(json["store"], "/home/u/.local/tasqx/tasks.db");
    assert!(
        text.contains("the daemon owns the store: /home/u/.local/tasqx/tasks.db"),
        "the human line must name the daemon's file: {text}"
    );
    // The local path must not be presented as the store — that is the lie
    // the incident was made of.
    assert_ne!(
        json["path"], "/tmp/scratch.db",
        "the client's db_path is NOT the store a daemon writes to"
    );
}

/// A daemon that predates D74 cannot be asked which store it owns, and the
/// answer must degrade to naming the socket rather than inventing a path.
#[test]
fn store_location_degrades_honestly_against_a_daemon_that_cannot_name_its_store() {
    let (json, text) = store_location(
        Some("tasqx-default"),
        None,
        false,
        None,
        Ok(PathBuf::from("/tmp/scratch.db")),
    );
    assert_eq!(json["backend"], "daemon");
    assert_eq!(json["routing"], "daemon");
    assert_eq!(json["store"], Value::Null);
    assert!(
        text.contains("cannot name it"),
        "an unanswerable question is said, not papered over: {text}"
    );
    assert_ne!(json["path"], "/tmp/scratch.db");
}

/// #184: the trap from the Observed section, decided in isolation — a live
/// daemon on the ambient socket, no `$TASQX_DB`, the exact condition under
/// which `api`/`mcp serve` used to say nothing while opening a different
/// store than the one the operator can see.
#[test]
fn ambient_socket_note_fires_when_a_live_daemon_goes_unrouted() {
    let note = ambient_socket_note(
        "api",
        Some("/tmp/tqd-ttd/s"),
        false,
        true,
        Some("/home/u/store.db"),
        "/home/u/.local/share/tasqx/tasks.db",
    )
    .unwrap_or_else(|| panic!("a live, unrouted daemon must produce a note"));
    assert!(note.contains("/tmp/tqd-ttd/s"), "name the socket: {note}");
    assert!(
        note.contains("/home/u/.local/share/tasqx/tasks.db"),
        "name the store this verb actually opened: {note}"
    );
    assert!(
        note.contains("/home/u/store.db"),
        "name the daemon's own store when it can be asked: {note}"
    );
    assert!(
        note.contains("D73"),
        "point at the decision that makes this ambient rather than refused: {note}"
    );
}

/// D73's ruling is untouched: a daemon that predates the field (or answers
/// `core.capabilities` without a `store`) still gets the note, just without
/// naming a file it cannot ask for — degrade honestly, the D74 rule
/// `store_location` already follows, applied here too.
#[test]
fn ambient_socket_note_degrades_when_the_daemon_cannot_name_its_store() {
    let note = ambient_socket_note(
        "mcp serve",
        Some("tasqx-default"),
        false,
        true,
        None,
        "/tmp/scratch.db",
    )
    .unwrap_or_else(|| panic!("a live, unrouted daemon must still produce a note"));
    assert!(note.contains("tasqx-default"), "{note}");
    assert!(note.contains("/tmp/scratch.db"), "{note}");
}

/// The four ways this must stay quiet — each isolated so a future change
/// cannot pass by only ever testing the OR of all four.
#[test]
fn ambient_socket_note_is_silent_without_a_live_divergent_store() {
    // No $TASQX_SOCK at all: nothing to route through, nothing to warn about.
    assert_eq!(
        ambient_socket_note("api", None, false, false, None, "/tmp/x.db"),
        None,
        "an unset $TASQX_SOCK must not produce a note"
    );
    // $TASQX_SOCK set, but nothing answers there (stale, or never a daemon).
    assert_eq!(
        ambient_socket_note(
            "api",
            Some("/tmp/stale.sock"),
            false,
            false,
            None,
            "/tmp/x.db"
        ),
        None,
        "an unreachable socket has no divergent store to warn about"
    );
    // $TASQX_SOCK set AND a daemon answers, but the operator already named
    // their own store — D73's env-var-stays-ambient case working as
    // intended, not the invisible-field trap #184 found.
    assert_eq!(
        ambient_socket_note(
            "api",
            Some("/tmp/tqd-ttd/s"),
            true,
            true,
            Some("/home/u/store.db"),
            "/home/u/store.db"
        ),
        None,
        "an explicit $TASQX_DB means the operator already chose — silence is correct"
    );
    // A reviewer rejected the first version of this fix over exactly this
    // case: $TASQX_SOCK set, a daemon answers, $TASQX_DB unset — but the
    // daemon happens to serve the very file this verb would open by
    // default anyway. There is no divergent store here: opening it
    // in-process answers from the right data, just without the daemon's
    // single-writer coordination, so the D73 note has nothing to warn
    // about. The task's own Verification annotation names "daemon serving
    // a non-default store" as a required precondition; this is the case
    // where that precondition does not hold.
    assert_eq!(
        ambient_socket_note(
            "api",
            Some("/tmp/tqd-ttd/s"),
            false,
            true,
            Some("/home/u/.local/share/tasqx/tasks.db"),
            "/home/u/.local/share/tasqx/tasks.db"
        ),
        None,
        "the daemon's store and the local default are the same file — nothing diverged"
    );
}
