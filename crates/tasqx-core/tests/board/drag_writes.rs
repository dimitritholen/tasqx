//! The writes a drag sends, and undoing the last one (#638).

use crate::support::{add, envelope, events, rig, task, write, Rig};
use serde_json::{json, Value};
use tasqx_core::daemon;

// ---- function: the writes a drag sends (#638) --------------------------------

/// Each drop's envelope lands, moves the task, and is attributed to the board
/// in the events table.
#[test]
fn each_drop_lands_and_is_attributed_to_the_board() {
    let r = rig();
    let (sid, _) = add(&r.socket, "dragged");
    let (other, _) = add(&r.socket, "running");
    {
        let mut c = daemon::try_connect(&r.socket).unwrap();
        c.request("task.start", &json!({ "ref": other })).unwrap();
    }
    let at = |s: &Rig| task(&s.socket, sid)["_rev"].as_i64().unwrap();
    let before = events(&r.socket).len();

    // Ready -> Active: start, displacing the running task (D6).
    let rep = write(
        r.port,
        "task.start",
        json!({ "ref": sid, "expected_rev": at(&r) }),
    );
    let env = envelope(&rep);
    assert_eq!(env["ok"], json!(true), "{env}");
    assert_eq!(env["result"]["auto_stopped"][0]["short_id"], json!(other));
    // Active -> Ready: stop.
    let env = envelope(&write(
        r.port,
        "task.stop",
        json!({ "ref": sid, "expected_rev": at(&r) }),
    ));
    assert_eq!(env["result"]["status"], "pending", "{env}");
    // Ready -> Backlog: wait a week.
    let env = envelope(&write(
        r.port,
        "task.modify",
        json!({ "ref": sid, "expected_rev": at(&r), "set": { "wait": "+1w" } }),
    ));
    assert_eq!(env["ok"], json!(true), "{env}");
    assert_eq!(task(&r.socket, sid)["status"], "backlog");
    // Backlog -> Ready: clear wait and scheduled.
    let env = envelope(&write(
        r.port,
        "task.modify",
        json!({ "ref": sid, "expected_rev": at(&r), "set": { "wait": null, "scheduled": null } }),
    ));
    assert_eq!(env["ok"], json!(true), "{env}");
    assert_eq!(task(&r.socket, sid)["status"], "pending");
    // Priority tray: H, then clear.
    for p in [json!("H"), Value::Null] {
        let env = envelope(&write(
            r.port,
            "task.modify",
            json!({ "ref": sid, "expected_rev": at(&r), "set": { "priority": p } }),
        ));
        assert_eq!(env["ok"], json!(true), "{env}");
        assert_eq!(task(&r.socket, sid)["priority"], p);
    }
    // Ready -> Done, Done -> Ready (reopen), then cancel from the tray.
    let env = envelope(&write(
        r.port,
        "task.done",
        json!({ "ref": sid, "expected_rev": at(&r) }),
    ));
    assert_eq!(env["ok"], json!(true), "{env}");
    let env = envelope(&write(
        r.port,
        "task.reopen",
        json!({ "ref": sid, "expected_rev": at(&r) }),
    ));
    assert_eq!(env["ok"], json!(true), "{env}");
    let env = envelope(&write(
        r.port,
        "task.cancel",
        json!({ "ref": sid, "expected_rev": at(&r) }),
    ));
    assert_eq!(env["result"]["status"], "cancelled", "{env}");

    let written = &events(&r.socket)[before..];
    assert!(written.len() >= 9, "{written:?}");
    for ev in written {
        assert_eq!(ev["actor"], "board", "{ev}");
    }
    assert!(
        events(&r.socket)[..before]
            .iter()
            .all(|e| e["actor"] == "user"),
        "the daemon's own callers stay `user`"
    );
}

/// A stale `expected_rev` — somebody changed the card since it was drawn — is
/// the core's `conflict`, carrying the current rev for the toast, and the
/// other session's change stands.
#[test]
fn a_stale_rev_is_a_conflict_not_an_overwrite() {
    let r = rig();
    let (sid, rev) = add(&r.socket, "contested");
    {
        let mut c = daemon::try_connect(&r.socket).unwrap();
        c.request(
            "task.modify",
            &json!({ "ref": sid, "set": { "priority": "L" } }),
        )
        .unwrap();
    }
    for (method, params) in [
        ("task.start", json!({ "ref": sid, "expected_rev": rev })),
        (
            "task.modify",
            json!({ "ref": sid, "expected_rev": rev, "set": { "priority": "H" } }),
        ),
    ] {
        let env = envelope(&write(r.port, method, params));
        assert_eq!(env["ok"], json!(false), "{method}: {env}");
        assert_eq!(env["error"]["code"], "conflict", "{method}");
        assert_eq!(env["error"]["data"]["current"], json!(rev + 1), "{method}");
    }
    let now = task(&r.socket, sid);
    assert_eq!(
        (now["status"].as_str(), now["priority"].as_str()),
        (Some("pending"), Some("L"))
    );
}

/// Undo takes back the board's own last write, and refuses once anything else
/// has been written since.
#[test]
fn undo_takes_back_the_last_drop_and_nothing_later() {
    let r = rig();
    let (sid, rev) = add(&r.socket, "undo me");
    let env = envelope(&write(
        r.port,
        "task.done",
        json!({ "ref": sid, "expected_rev": rev }),
    ));
    assert_eq!(env["ok"], json!(true), "{env}");
    let env = envelope(&write(
        r.port,
        "event.revert",
        json!({ "ref": sid, "expected_rev": rev + 1 }),
    ));
    assert_eq!(env["result"]["reverted"]["op"], "done", "{env}");
    assert_eq!(task(&r.socket, sid)["status"], "pending");
    assert_eq!(events(&r.socket).last().unwrap()["actor"], "board");

    let at = task(&r.socket, sid)["_rev"].as_i64().unwrap();
    let env = envelope(&write(
        r.port,
        "task.modify",
        json!({ "ref": sid, "expected_rev": at, "set": { "priority": "H" } }),
    ));
    assert_eq!(env["ok"], json!(true), "{env}");
    add(&r.socket, "somebody else's later write");
    let env = envelope(&write(
        r.port,
        "event.revert",
        json!({ "ref": sid, "expected_rev": at + 1 }),
    ));
    assert_eq!(env["error"]["code"], "conflict", "{env}");
    assert_eq!(task(&r.socket, sid)["priority"], "H", "nothing was undone");
}
