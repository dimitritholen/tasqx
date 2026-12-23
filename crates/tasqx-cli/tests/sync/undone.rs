//! What somebody took back on one computer stays so after a sync with another,
//! by hand and automatic (D372, D373).

use std::process::Stdio;

use serde_json::Value;

use crate::world::{Machine, World, DUE};

/// The two ways to sync one machine.
type Sync = fn(&Machine) -> Value;

const WAYS: [(&str, Sync); 2] = [("hand", by_hand), ("auto", by_itself)];

fn by_hand(m: &Machine) -> Value {
    m.json(&["sync"])
}

/// As the daemon starts it: the sync ends when its stdin closes.
fn by_itself(m: &Machine) -> Value {
    let mut sync = m.cmd(&["--json", "sync", "--automatic"]);
    sync.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = sync.spawn().expect("spawn tasqx");
    let held = child.stdin.take();
    let out = child.wait_with_output().expect("its answer");
    drop(held);
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).expect("--json prints JSON")
}

/// Two machines on one folder that hold the same, automatic sync on.
fn equal_pair<'w>(world: &'w World, seed: &[&[&str]]) -> (Machine<'w>, Machine<'w>) {
    let (a, b) = (world.machine("a"), world.machine("b"));
    for args in seed {
        a.ok(args);
    }
    for m in [&a, &b] {
        m.set_up();
        m.ok(&["config", "set", "sync.automatic", "true"]);
        m.ok(&["sync"]);
    }
    (a, b)
}

/// After each has seen the other, neither has anything to send.
fn assert_at_rest(sync: Sync, machines: [&Machine; 2]) {
    for m in machines.into_iter().chain(machines) {
        let again = sync(m);
        assert_eq!(again["pushed"], false, "{again}");
    }
}

fn is_archived(m: &Machine, name: &str) -> bool {
    let all = m.json(&["projects", "--all"]);
    let mut all = all["projects"].as_array().unwrap().iter();
    all.any(|p| p["name"] == name && p["archived"] == true)
}

#[test]
fn a_project_stays_as_somebody_last_put_it() {
    for (way, sync) in WAYS {
        let world = World::new(&format!("undone-archive-{way}"));
        let (a, b) = equal_pair(&world, &[&["init", "work"], &["init", "side"]]);
        a.ok(&["archive", "side"]);
        // The shared copy moves meanwhile, so that A has to merge it.
        b.ok(&["add", "Elsewhere"]);
        sync(&b);
        for m in [&a, &b, &a] {
            sync(m);
        }
        assert!(is_archived(&a, "side") && is_archived(&b, "side"), "{way}");
        assert_at_rest(sync, [&a, &b]);

        b.ok(&["unarchive", "side"]);
        for m in [&b, &a] {
            sync(m);
        }
        assert!(!is_archived(&a, "side") && !is_archived(&b, "side"));
        assert_at_rest(sync, [&a, &b]);
    }
}

/// D22: the other computer has the archived project as its default.
#[test]
fn a_default_that_is_archived_elsewhere_stops_no_sync() {
    let world = World::new("undone-default");
    let (a, b) = equal_pair(&world, &[&["init", "work"]]);
    a.ok(&["archive", "work"]);
    b.ok(&["add", "Elsewhere"]);
    for m in [&b, &a, &b, &a] {
        by_hand(m);
    }
    for m in [&a, &b] {
        assert!(is_archived(m, "work"));
        assert_eq!(m.export()["default_project"], Value::Null);
    }
    assert_at_rest(by_hand, [&a, &b]);
}

fn titles(m: &Machine) -> Vec<Value> {
    let tasks = m.export()["tasks"].clone();
    let titles = tasks.as_array().unwrap().iter();
    titles.map(|t| t["title"].clone()).collect()
}

#[test]
fn an_undone_completion_leaves_no_next_task_on_either_computer() {
    for (way, sync) in WAYS {
        let world = World::new(&format!("undone-done-{way}"));
        let (a, b) = equal_pair(&world, &[&["add", "water", DUE, "every:day"]]);
        a.ok(&["done", "1"]);
        sync(&a);
        sync(&b);
        assert_eq!(titles(&b).len(), 2, "{way}");
        a.ok(&["undo"]);
        // The shared copy moves meanwhile, so that A has to merge it.
        b.ok(&["add", "Elsewhere"]);
        for m in [&b, &a, &b, &a] {
            sync(m);
        }
        for m in [&a, &b] {
            assert_eq!(titles(m), ["water", "Elsewhere"], "{way}");
        }
        assert_at_rest(sync, [&a, &b]);
    }
}
