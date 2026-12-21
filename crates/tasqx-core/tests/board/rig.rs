//! The rig itself: it reports a daemon that will not start, stops the one it
//! started and never opens an old store (tasks 80 and 103).

use crate::support::{rig, scratch, start_daemon, SLOW_NOT_BROKEN};
use serde_json::json;
use std::thread;
use std::time::{Duration, Instant};
use tasqx_core::{daemon, Engine};

// ---- the rig itself (task 80) ------------------------------------------------

/// A daemon that cannot start fails its test at once and says why. The rig
/// used to `expect` inside a thread nobody joined, so a store that would not
/// open looked like a slow daemon: twenty seconds of polling, then "never
/// became connectable" with the reason thrown away.
#[test]
fn a_daemon_that_cannot_start_fails_the_rig_at_once_with_its_reason() {
    let s = scratch();
    // A directory is no store: `Engine::open` refuses it.
    let not_a_store = s.dir.path().to_string_lossy().into_owned();
    let t0 = Instant::now();
    let panic = std::panic::catch_unwind(|| {
        start_daemon(&not_a_store, &s.socket);
    })
    .expect_err("a store that cannot open must fail the rig");
    let message = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "the rig waited out its deadline ({:?}) instead of reporting the failure",
        t0.elapsed()
    );
    assert!(
        message.contains("cannot open store"),
        "the panic must carry the daemon's own error, got: {message}"
    );
}

/// Dropping a rig stops its daemon. Every daemon the file starts used to live
/// until the test binary exited, each with its accept loop, poller and
/// reminder thread still running beside the tests that came after it.
#[test]
fn dropping_a_rig_stops_its_daemon() {
    let r = rig();
    let socket = r.socket.clone();
    assert!(daemon::try_connect(&socket).is_some(), "rig daemon is up");
    drop(r);
    let deadline = Instant::now() + SLOW_NOT_BROKEN;
    while daemon::try_connect(&socket).is_some() {
        assert!(
            Instant::now() < deadline,
            "the daemon at {socket} outlived its rig"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// A rig's store starts empty even when an earlier run left stores behind
/// (task 103). Stores used to be named `tasqx-board-test-<pid>-<n>.db` in the
/// shared temp dir and were never removed, so once Windows reused a PID a
/// test opened the earlier process's store, tasks and all.
#[test]
fn a_rig_never_opens_a_store_an_earlier_run_left_behind() {
    let seed = tempfile::tempdir().unwrap();
    let seeded = seed.path().join("leftover.db");
    {
        let e = Engine::open(&seeded.to_string_lossy()).unwrap();
        e.task_add(&json!({ "title": "left by an earlier run" }))
            .unwrap();
    }
    // Every name the old scheme could hand this process next.
    let planted: Vec<_> = (0..256)
        .map(|n| {
            std::env::temp_dir().join(format!("tasqx-board-test-{}-{n}.db", std::process::id()))
        })
        .filter(|p| !p.exists())
        .collect();
    for p in &planted {
        std::fs::copy(&seeded, p).unwrap();
    }
    let r = rig();
    let mut c = daemon::try_connect(&r.socket).expect("daemon");
    let listed = c.request("task.list", &json!({})).unwrap();
    drop((c, r));
    for p in &planted {
        let _ = std::fs::remove_file(p);
    }
    let tasks = listed["result"]["tasks"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        tasks.is_empty(),
        "a fresh rig listed another run's tasks: {listed}"
    );
}
