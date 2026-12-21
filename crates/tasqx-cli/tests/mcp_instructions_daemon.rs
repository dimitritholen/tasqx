//! `tasqx mcp instructions` through a daemon (D332): the store it reads is the
//! daemon's, also when that daemon is older than the method.

mod common;
#[path = "common/world.rs"]
mod world;

use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use world::{start_daemon, via_daemon, world, World};

/// A daemon store with one standing ruling, and what `initialize` packs from
/// it in `dir`.
fn ruled_store(w: &World, dir: &Path) -> String {
    let engine = tasqx_core::Engine::open(&w.daemon_db.to_string_lossy()).expect("open");
    let doc = json!({ "title": "the daemon's rule", "body": "Its gist.",
                                  "standing": true });
    engine.memory_add(&doc).expect("standing doc");
    let packed =
        tasqx_core::mcp::handshake_instructions(&engine, Some(dir), tasqx_core::Scope::Read, None);
    packed.expect("pack").text
}

/// D332: `tasqx mcp instructions` is a read like any other (D204): it prints
/// the daemon's rulings, never the local store's, and `--socket` is honoured.
#[test]
fn mcp_instructions_reads_through_the_daemon() {
    let w = world("mcpinstr");
    let dir = w.config_dir.clone();
    let want = ruled_store(&w, &dir);
    let shutdown = start_daemon(&w);

    let out = via_daemon(&w)
        .env_remove("TASQX_SOCK")
        .current_dir(&dir)
        .args(["--socket", &w.sock, "--json", "mcp", "instructions"])
        .output()
        .expect("run");
    let refused = via_daemon(&w)
        .args(["--socket", &w.sock, "mcp", "serve"])
        .output()
        .expect("run");
    shutdown.store(true, Ordering::Relaxed);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let got: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(got["instructions"], want.as_str());
    assert!(want.contains("the daemon's rule: Its gist."), "{want}");
    assert_eq!(refused.status.code(), Some(2), "`serve` still refuses it");
}

/// A daemon from before `memory.rulings`: it refuses the method as unknown, and
/// says which store it owns only when `named`.
fn old_daemon(w: &World, named: bool) -> JoinHandle<()> {
    let store = w.daemon_db.to_string_lossy().into_owned();
    let answer = move |_: usize, request: &Value| {
        let method = request["method"].as_str().unwrap_or_default();
        Some(vec![match method {
            "core.capabilities" if named => json!({ "ok": true, "result": { "store": store } }),
            "core.capabilities" => json!({ "ok": true, "result": { "api": "1" } }),
            _ => json!({ "ok": false, "error": {
                "code": "bad_request",
                "message": format!("unknown method: {method} — call core.capabilities"),
            } }),
        }])
    };
    tasqx_core::test_support::scripted_daemon(&w.sock, 1, answer).expect("bind")
}

/// D332: a daemon from before `memory.rulings` refuses it as an unknown
/// method. The rulings are then read from the store that daemon names, in
/// either scope; one that names none is refused, because any other file could
/// hold another workspace's rulings.
#[test]
fn mcp_instructions_works_with_a_daemon_that_does_not_know_the_method() {
    for (tag, named, scope) in [
        ("olddaemon", true, "read"),
        ("olddaemonw", true, "write"),
        ("oldnameless", false, "read"),
    ] {
        let w = world(tag);
        let dir = w.config_dir.clone();
        ruled_store(&w, &dir);
        let old = old_daemon(&w, named);

        let out = via_daemon(&w)
            .current_dir(&dir)
            .args(["mcp", "instructions", "--scope", scope])
            .output()
            .expect("run");
        old.join().expect("the stand-in daemon");
        let text = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if named {
            assert!(out.status.success(), "{tag}: {stderr}");
            assert!(
                text.contains("the daemon's rule: Its gist."),
                "{tag}: {text}"
            );
        } else {
            assert_eq!(out.status.code(), Some(2), "{tag}: {stderr}");
            assert!(stderr.contains("too old"), "{tag}: {stderr}");
        }
    }
}

/// D332: the fallback only ever reads the store an old daemon names. A missing
/// file is an error and stays missing, and one of an earlier schema is not
/// migrated: that store is the daemon's.
#[test]
fn the_old_daemon_fallback_never_creates_or_migrates_a_store() {
    let run = |tag: &str, prepare: &dyn Fn(&World)| {
        let w = world(tag);
        prepare(&w);
        let old = old_daemon(&w, true);
        let out = via_daemon(&w)
            .current_dir(&w.config_dir)
            .args(["mcp", "instructions"])
            .output()
            .expect("run");
        old.join().expect("the stand-in daemon");
        (w, out)
    };

    let (w, out) = run("oldgone", &|_| {});
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("cannot open store"), "{stderr}");
    assert!(!w.daemon_db.exists(), "the fallback created the store");

    // SQLite keeps `user_version` in bytes 60 to 63 of the file.
    let header = |w: &World| std::fs::read(&w.daemon_db).expect("read the store");
    let (w, _) = run("oldschema", &|w| {
        let path = w.daemon_db.to_string_lossy();
        drop(tasqx_core::Engine::open(&path).expect("open"));
        let mut bytes = header(w);
        bytes[60..64].copy_from_slice(&1u32.to_be_bytes());
        std::fs::write(&w.daemon_db, bytes).expect("stamp");
    });
    assert_eq!(
        header(&w)[60..64],
        1u32.to_be_bytes(),
        "the fallback migrated the daemon's store"
    );
}
