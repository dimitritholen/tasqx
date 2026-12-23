//! `store.export`: its filter, its snapshot and what a round trip keeps.

use super::*;

/// A file-backed store, so a second connection can hold the write lock
/// against it. `:memory:` is private to one connection, so the snapshot
/// guarantees below are simply not observable there.
struct TempStore {
    path: std::path::PathBuf,
}

impl TempStore {
    fn new(label: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        TempStore {
            path: std::env::temp_dir().join(format!(
                "tasqx-transfer-{label}-{}-{n}.db",
                std::process::id()
            )),
        }
    }

    fn open_engine(&self) -> Engine {
        Engine::open(self.path.to_str().expect("UTF-8 temp path")).expect("open test store")
    }
}

impl Drop for TempStore {
    fn drop(&mut self) {
        // -wal/-shm too: WAL leaves both beside the database file.
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.path.display()));
        }
    }
}

/// D109: `store.export`'s `filter` is the third of the three call sites
/// sharing `validate_filter_projects` (`task.list`, `report.summary` are
/// the other two). An unknown/wrong-case `project:` must refuse here too.
#[test]
fn store_export_refuses_a_project_filter_naming_no_live_project() {
    let e = Engine::open_in_memory().expect("open");
    e.project_create(&json!({ "name": "work" }))
        .expect("create project");
    e.task_add(&json!({ "title": "t", "project": "work" }))
        .expect("add");

    let err = e
        .store_export(&json!({ "filter": "project:WORK" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(err.message.contains("WORK"), "{}", err.message);

    // The exact, correctly-cased name still exports, as always.
    let out = e
        .store_export(&json!({ "filter": "project:work" }))
        .expect("export");
    assert_eq!(out["tasks"].as_array().unwrap().len(), 1);
}

/// `store_export` must read all of its statements from ONE snapshot: in WAL
/// each statement otherwise takes its own, so a writer committing between
/// them tears the document (tasks read before a `done`, annotations after).
/// Structural, because the interleaving point is inside SQLite and rusqlite's
/// `hooks` feature — the only way to drive a write from between two of our
/// reads — is not compiled in. The companion test below pins the two things
/// about the guard that ARE observable.
#[test]
fn store_export_opens_its_snapshot_before_the_first_read() {
    // Through the shared lexer, comments blanked: this function's own
    // prose names the two constructors it deliberately does NOT use, and a
    // scanner that cannot tell code from a comment would read that as the
    // defect it is warning about.
    let roster = crate::engine_sources::production_of(crate::engine_sources::read());
    let body = roster
        .iter()
        .find_map(|(_, text)| crate::rust_source::fn_body(text, "store_export"))
        .expect("store_export exists");
    let body = body.as_str();

    let guard = body
        .find("unchecked_transaction()")
        .expect("store_export must open a transaction so its reads share one snapshot");
    let first_read = body
        .find("self.load_task_snapshots_for(")
        .expect("store_export loads the task relation");
    assert!(
        guard < first_read,
        "the snapshot pins at the first read, so the transaction must be opened before it"
    );
    assert!(
        !body.contains("let _ = self.conn.unchecked_transaction"),
        "a `_` binding drops the transaction on the spot, making the guard a no-op"
    );
    // DEFERRED, never IMMEDIATE: an exporting reader that takes the write
    // lock blocks every writer for the length of the export, which is
    // exactly what §2's "concurrent readers never block" forbids.
    for forbidden in ["begin_mutation", "Immediate"] {
        assert!(
            !body.contains(forbidden),
            "store_export must not take the write lock ({forbidden})"
        );
    }
}

/// The two observable halves of the same guard: it must not take the write
/// lock (or this export would wait out `busy_timeout` and fail while another
/// process holds it), and it must be released when the export returns (a
/// leaked transaction makes the next `BEGIN IMMEDIATE` fail outright).
#[test]
fn store_export_neither_takes_the_write_lock_nor_leaks_its_transaction() {
    let store = TempStore::new("export-snapshot");
    let e = store.open_engine();
    e.task_add(&json!({ "title": "one" })).expect("add");

    let blocker = Connection::open(&store.path).expect("second connection");
    blocker
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the write lock");

    let exported = e
        .store_export(&json!({}))
        .expect("a read must not wait on a writer");
    assert_eq!(exported["tasks"].as_array().expect("tasks").len(), 1);

    blocker.execute_batch("ROLLBACK").expect("release");
    drop(blocker);

    e.task_add(&json!({ "title": "two" }))
        .expect("add after export");
    assert_eq!(exported_task_count(&e), 2);
}

/// #176: `store.export` carried no event log at all, so a store restored
/// from a backup answered `chart heatmap`/`chart throughput` (both of
/// which read `event.list`, see `tasqx-cli/src/chart/`) as if no task
/// had ever been completed — while `task.list status:done` still counted
/// every one of them, because task rows round-tripped fine. This pins
/// that the `done` event survives an export/import cycle into a FRESH
/// store, which is the whole of what a restore promises.
#[test]
fn store_export_carries_the_event_log_so_a_restore_keeps_its_done_history() {
    let e = Engine::open_in_memory().expect("open");
    let added = e.task_add(&json!({ "title": "ship it" })).expect("add");
    let sid = added["short_id"].as_i64().expect("short_id");
    e.task_start(&json!({ "ref": sid })).expect("start");
    e.task_stop(&json!({ "ref": sid })).expect("stop");
    e.task_done(&json!({ "ref": sid })).expect("done");

    let doc = e.store_export(&json!({})).expect("export");
    let events = doc["events"].as_array().expect("events array");
    let ops: Vec<&str> = events
        .iter()
        .map(|ev| ev["op"].as_str().expect("op is a string"))
        .collect();
    assert!(
        ops.contains(&"done"),
        "the export must carry the `done` event: {ops:?}"
    );

    let fresh = Engine::open_in_memory().expect("open fresh");
    let imported = fresh.store_import(&doc).expect("import");
    assert!(imported["events_imported"].as_i64().unwrap() >= events.len() as i64);

    let restored_ops: Vec<Value> = fresh
        .event_list(&json!({ "entity": "task", "limit": 100 }))
        .expect("event.list")["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|ev| ev["op"].clone())
        .collect();
    assert!(
        restored_ops.contains(&json!("done")),
        "a restored store must still be able to answer `chart heatmap`'s question: {restored_ops:?}"
    );
}

/// #1116/D207: a restore that cannot be checked is a restore nobody can
/// trust. Exporting a real store and importing it into a fresh one gave
/// back fewer annotations and MORE events, beside an unfiltered export
/// reporting `dropped_events: 6` — every difference intended, none of
/// them stated. Pinned here: everything that travels comes back exactly
/// (the restored store exports the same document), and every row that
/// does not is counted on the side that left it out.
#[test]
fn a_round_trip_restores_everything_and_counts_what_it_leaves_out() {
    let e = Engine::open_in_memory().expect("open");
    e.project_create(&json!({ "name": "work", "description": "the job" }))
        .expect("project");
    let a = e
        .task_add(&json!({ "title": "A", "project": "work", "tags": ["x"] }))
        .expect("add A");
    let b = e.task_add(&json!({ "title": "B" })).expect("add B");
    let (a_sid, b_sid) = (a["short_id"].clone(), b["short_id"].clone());
    e.dependency_add(&json!({ "ref": a_sid, "depends_on": b_sid }))
        .expect("dep");
    e.check_add(&json!({ "ref": a_sid, "body": "it works" }))
        .expect("check");
    let kept = e
        .annotation_add(&json!({ "ref": a_sid, "body": "first draft" }))
        .expect("note")["annotation"]["id"]
        .clone();
    e.annotation_update(&json!({ "ref": a_sid, "annotation_id": kept, "body": "edited" }))
        .expect("edit");
    let gone = e
        .annotation_add(&json!({ "ref": a_sid, "body": "a mistake" }))
        .expect("note")["annotation"]["id"]
        .clone();
    e.annotation_remove(&json!({ "ref": a_sid, "annotation_id": gone }))
        .expect("remove");
    e.task_start(&json!({ "ref": b_sid })).expect("timer");
    let r = e
        .task_add(&json!({ "title": "R", "recurrence": "every week" }))
        .expect("recurring");
    e.task_done(&json!({ "ref": r["short_id"].clone() }))
        .expect("done spawns the next");
    e.memory_add(&json!({ "title": "kept doc", "body": "k", "project": "work" }))
        .expect("doc");
    let removed_doc = e
        .memory_add(&json!({ "title": "gone doc", "body": "g" }))
        .expect("doc")["id"]
        .clone();
    e.memory_remove(&json!({ "id": removed_doc }))
        .expect("remove doc");

    let dir = file_dir("round-trip");
    let doc = e.store_export(&json!({})).expect("export");
    // The tombstone of the removed note, and the `memory.add` naming the
    // removed doc's title (D197: only its removal travels), are left out
    // — and counted: the second in the document, both in `out_path`'s
    // answer, which is not the document and so may count what changes.
    assert_eq!(doc["dropped_events"], json!(1), "{doc}");
    let answer = |e: &Engine, name: &str| {
        let out = dir.join(name);
        e.store_export(&json!({ "out_path": out.to_str().unwrap() }))
            .expect("export to a file")
    };
    let first = answer(&e, "first.json");
    assert_eq!(first["removed_annotations"], json!(1), "{first}");
    assert_eq!(first["dropped_events"], json!(1), "{first}");
    assert_eq!(first["skipped_events"], json!(0), "{first}");
    for key in ["removed_annotations", "skipped_events"] {
        assert!(doc.get(key).is_none(), "{key} would break D12's identity");
    }

    let fresh = Engine::open_in_memory().expect("open fresh");
    let imported = fresh.store_import(&doc).expect("import");
    let events = doc["events"].as_array().expect("events").len() as i64;
    assert_eq!(imported["events_imported"], json!(events), "{imported}");
    // One `import` per task and per project, one `memory.add` per doc and one
    // for the default project (D366): the restore's own record of itself, on
    // top of what it carried in.
    let rows = ["tasks", "projects", "docs"].map(|kind| doc[kind].as_array().unwrap().len());
    let logged = rows.iter().sum::<usize>() + 1;
    assert_eq!(imported["events_logged"], json!(logged), "{imported}");

    let again = fresh.store_export(&json!({})).expect("re-export");
    // `urgency` is scored at the instant of each export, not stored.
    let unscored = |d: &Value| {
        let mut tasks = d["tasks"].clone();
        for t in tasks.as_array_mut().unwrap() {
            t.as_object_mut().unwrap().remove("urgency");
        }
        tasks
    };
    assert_eq!(unscored(&doc), unscored(&again), "tasks did not round-trip");
    for key in ["projects", "docs", "links", "events", "default_project"] {
        assert_eq!(doc[key], again[key], "{key} did not round-trip");
    }
    // The second hop leaves out exactly what the import logged, and has
    // no tombstone or removed doc of its own to leave out.
    let second = answer(&fresh, "second.json");
    assert_eq!(second["skipped_events"], json!(logged), "{second}");
    assert_eq!(second["removed_annotations"], json!(0), "{second}");
    assert_eq!(second["dropped_events"], json!(0), "{second}");
}
