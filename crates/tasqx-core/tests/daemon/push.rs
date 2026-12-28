//! What a subscriber is pushed after a write, in the daemon or beside it.

use crate::support::{
    ok, start_daemon, subscribe_events, unique_target, wait_for_op, SLOW_NOT_BROKEN,
};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;
use tasqx_core::daemon;
use tasqx_core::daemon::Frame;
use tasqx_core::{dispatch, Engine};

#[test]
fn subscriber_receives_push_after_in_daemon_mutation() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);

    // Subscriber connection, drained on its own thread with a timeout.
    let mut sub = daemon::try_connect(&sock).expect("connect sub");
    sub.subscribe().expect("subscribe");
    let (tx, rx) = mpsc::channel::<Value>();
    thread::spawn(move || {
        while let Ok(Some(frame)) = sub.next_frame() {
            if let Frame::Event(v) = frame {
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
    });

    // A second connection applies a mutation *through the daemon*.
    let mut writer = daemon::try_connect(&sock).expect("connect writer");
    let added = writer
        .request("task.add", &json!({ "title": "live update me" }))
        .unwrap();
    let short_id = ok(&added).get("short_id").and_then(Value::as_i64).unwrap();

    let evt = rx
        .recv_timeout(SLOW_NOT_BROKEN)
        .expect("no task.changed push arrived");
    assert_eq!(evt.get("event"), Some(&json!("task.changed")));
    let data = evt.get("data").unwrap();
    assert_eq!(
        data.get("op"),
        Some(&json!("add")),
        "push carries the event op"
    );
    assert_eq!(
        data.get("short_id"),
        Some(&json!(short_id)),
        "push carries the changed short_id"
    );

    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

#[test]
fn subscriber_receives_push_from_external_write() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);

    let mut sub = daemon::try_connect(&sock).expect("connect sub");
    sub.subscribe().expect("subscribe");
    let (tx, rx) = mpsc::channel::<Value>();
    thread::spawn(move || {
        while let Ok(Some(frame)) = sub.next_frame() {
            if let Frame::Event(v) = frame {
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
    });

    // A SEPARATE Engine on the same DB file writes directly — no daemon
    // involved. The poller must detect the new event row and push it.
    let external = Engine::open(&db).expect("second engine on same db");
    let res = dispatch(
        &external,
        "task.add",
        &json!({ "title": "written out-of-band" }),
    )
    .unwrap();
    let short_id = res.get("short_id").and_then(Value::as_i64).unwrap();
    drop(external);

    let evt = rx
        .recv_timeout(SLOW_NOT_BROKEN)
        .expect("external write not detected");
    assert_eq!(evt.get("event"), Some(&json!("task.changed")));
    assert_eq!(
        evt.get("data").and_then(|d| d.get("short_id")),
        Some(&json!(short_id))
    );

    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

/// Every request pumps, reads included (#738), so what keeps a subscriber from
/// seeing one write twice is the shared watermark alone: reads between two
/// writes must push nothing, and the next push must be the second write.
#[test]
fn reads_after_a_write_push_nothing_until_the_next_write() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);
    let rx = subscribe_events(&sock);

    let mut client = daemon::try_connect(&sock).expect("connect client");
    let first = client
        .request("task.add", &json!({ "title": "first" }))
        .unwrap();
    let first_id = ok(&first).get("short_id").and_then(Value::as_i64).unwrap();
    assert_eq!(wait_for_op(&rx, "add")["data"]["short_id"], json!(first_id));

    for (method, params) in [
        ("task.list", json!({})),
        ("task.get", json!({ "ref": first_id })),
        ("core.capabilities", json!({})),
    ] {
        ok(&client.request(method, &params).unwrap());
    }

    let second = client
        .request("task.add", &json!({ "title": "second" }))
        .unwrap();
    let second_id = ok(&second).get("short_id").and_then(Value::as_i64).unwrap();
    let next = rx
        .recv_timeout(SLOW_NOT_BROKEN)
        .expect("the second write's push");
    assert_eq!(
        (next["data"]["op"].clone(), next["data"]["short_id"].clone()),
        (json!("add"), json!(second_id)),
        "a read re-pushed an event the watermark had already passed"
    );

    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

/// D393: what was rolled back is nobody's news.
#[test]
fn a_dry_run_and_a_refused_bulk_reach_no_subscriber() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);
    let mut writer = daemon::try_connect(&sock).expect("connect writer");
    for title in ["one", "two"] {
        ok(&writer
            .request("task.add", &json!({ "title": title }))
            .unwrap());
    }
    let events = subscribe_events(&sock);
    let mut bulk = |tasks: Value, dry_run: bool| {
        let changes = json!([{ "method": "task.cancel" }]);
        let ask = json!({ "tasks": tasks, "changes": changes, "dry_run": dry_run });
        writer.request("task.bulk", &ask).unwrap()
    };
    let both = json!([{ "ref": 1 }, { "ref": 2 }]);
    ok(&bulk(both.clone(), true));
    let refused = bulk(json!([{ "ref": 1 }, { "ref": 9 }]), false);
    assert_eq!(refused["ok"], false, "{refused}");
    ok(&bulk(both, false));

    // Pushes come in the order of the log, so an earlier one would be among them.
    let cancelled = [wait_for_next(&events), wait_for_next(&events)];
    assert_eq!(cancelled.map(|e| e["data"]["short_id"].clone()), [1, 2]);
    assert!(events
        .recv_timeout(std::time::Duration::from_millis(300))
        .is_err());
    shutdown.store(true, Ordering::Relaxed);
}

fn wait_for_next(events: &mpsc::Receiver<Value>) -> Value {
    events.recv_timeout(SLOW_NOT_BROKEN).expect("a push")
}
