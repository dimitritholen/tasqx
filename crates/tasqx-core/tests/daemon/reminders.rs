//! Reminders over the daemon (§9).

use crate::support::{
    ok, start_daemon_with_notifier, subscribe_events, unique_target, wait_for_op, Collecting,
};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tasqx_core::daemon;

/// The headless verification surface (§9): a ripe reminder must reach a `watch`
/// subscriber as an ordinary event push, with no OS notification involved.
///
/// Time is not slept for — the reminder is set to an instant already long past,
/// so it is ripe the moment the scheduler sees it. The only wait is on the push
/// itself, with a timeout, exactly as the other daemon tests do.
///
/// The store is in memory, because the push follows a commit the reminder
/// thread makes, and on a file store that commit waits on the disk (#143). On a
/// loaded Windows runner a store open in the same process took 15 s while the
/// 5 s this test then waited ran out, with no `could not record reminder` line
/// logged: the push was late behind an fsync, not lost. What this test pins is the
/// push itself, and an in-memory store keeps the disk out of it. Reminders
/// that survive a restart need a file, and the restart test below keeps one.
#[test]
fn subscriber_receives_a_reminded_push_when_a_reminder_ripens() {
    let (_, sock) = unique_target();
    let collector: Arc<Collecting> = Arc::new(Collecting::default());
    let shutdown = start_daemon_with_notifier(":memory:", &sock, collector.clone());
    let rx = subscribe_events(&sock);

    let mut writer = daemon::try_connect(&sock).expect("connect writer");
    // An absolute reminder in the past => ripe immediately, deterministically.
    let added = writer
        .request(
            "task.add",
            &json!({ "title": "ripe now", "remind": "2020-01-01T00:00:00Z" }),
        )
        .unwrap();
    let short_id = ok(&added).get("short_id").and_then(Value::as_i64).unwrap();

    let evt = wait_for_op(&rx, "reminded");
    assert_eq!(evt.get("event"), Some(&json!("task.changed")));
    assert_eq!(
        evt["data"]["short_id"],
        json!(short_id),
        "the push names the reminded task"
    );

    // The event log is the durable record behind that push.
    let evts = writer
        .request("event.list", &json!({ "ref": short_id, "limit": 100 }))
        .unwrap();
    let reminded: Vec<&Value> = ok(&evts)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["op"] == json!("reminded"))
        .collect();
    assert_eq!(reminded.len(), 1, "exactly one reminded event");
    assert_eq!(reminded[0]["payload"]["at"], json!("2020-01-01T00:00:00Z"));

    // And the notifier ran — once, for this task.
    collector.wait_for("ripe now");
    assert_eq!(collector.titles(), vec!["ripe now".to_string()]);

    shutdown.store(true, Ordering::Relaxed);
}

/// Dedupe across a daemon **restart** (§9): a reminder already delivered must not
/// fire again when a fresh daemon rebuilds its heap from the same store.
///
/// The negative assertion is made deterministic with a barrier rather than a
/// sleep: a *second* task's reminder is fired by the restarted daemon, which
/// proves it completed a full scheduling pass — only then is the first task's
/// event count asserted.
///
/// The restart binds a *fresh* socket against the same store. Dedupe lives in
/// the store, not the transport, and reusing the address would only test how
/// fast Windows releases a named pipe whose connection threads are still
/// unwinding — a different (and irrelevant) race.
#[test]
fn a_restarted_daemon_does_not_refire_an_already_reminded_reminder() {
    let (db, sock) = unique_target();
    let (_, sock2) = unique_target();

    // ---- first run: the reminder ripens and fires.
    let first_collector: Arc<Collecting> = Arc::new(Collecting::default());
    let shutdown = start_daemon_with_notifier(&db, &sock, first_collector.clone());
    let rx = subscribe_events(&sock);
    let mut writer = daemon::try_connect(&sock).expect("connect writer");
    let added = writer
        .request(
            "task.add",
            &json!({ "title": "fire once", "remind": "2020-01-01T00:00:00Z" }),
        )
        .unwrap();
    let short_id = ok(&added).get("short_id").and_then(Value::as_i64).unwrap();
    wait_for_op(&rx, "reminded");
    first_collector.wait_for("fire once");
    assert_eq!(first_collector.titles(), vec!["fire once".to_string()]);
    drop(writer);
    shutdown.store(true, Ordering::Relaxed);

    // ---- restart against the SAME store.
    let second_collector: Arc<Collecting> = Arc::new(Collecting::default());
    let shutdown2 = start_daemon_with_notifier(&db, &sock2, second_collector.clone());
    let rx2 = subscribe_events(&sock2);
    let mut writer2 = daemon::try_connect(&sock2).expect("connect writer 2");

    // The barrier: a new ripe reminder the restarted daemon must deliver.
    writer2
        .request(
            "task.add",
            &json!({ "title": "barrier", "remind": "2020-01-02T00:00:00Z" }),
        )
        .unwrap();
    wait_for_op(&rx2, "reminded");
    second_collector.wait_for("barrier");

    // The restarted daemon has now demonstrably run a full scheduling pass.
    // The first task must still carry exactly one `reminded` event.
    let evts = writer2
        .request("event.list", &json!({ "ref": short_id, "limit": 100 }))
        .unwrap();
    let n = ok(&evts)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["op"] == json!("reminded"))
        .count();
    assert_eq!(
        n, 1,
        "a restart must not re-fire an already-reminded reminder"
    );
    assert_eq!(
        second_collector.titles(),
        vec!["barrier".to_string()],
        "only the new reminder is delivered after the restart"
    );

    shutdown2.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}
