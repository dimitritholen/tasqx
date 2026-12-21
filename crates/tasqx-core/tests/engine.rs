//! Core behavioral tests (the ones the brief requires):
//!  * storage round-trip
//!  * lifecycle transitions + an invalid transition => conflict
//!  * the same-transaction event-log invariant (commit => exactly one event;
//!    rollback => no event), per-op for the dependency edges and as a
//!    whole-surface floor for every handler that opens a mutation
//!  * an end-to-end envelope integration test

mod common;
#[path = "../src/engine_sources.rs"]
mod engine_sources;
#[path = "support/rust_source.rs"]
mod rust_source;

use std::collections::BTreeSet;

use common::{count, engine};

use rusqlite::params;
use serde_json::{json, Value};
use tasqx_core::engine::{NOT_UNDOABLE, UNDOABLE_OPS};
use tasqx_core::{dispatch, handle_envelope, storage, Engine, ErrorCode};

/// The roster's exact results on a tree with two sibling subdirectories, a
/// deeper `.rs` file and a non-`.rs` file. Checking the real tree for "some
/// nested path" passed with either sibling subtree dropped, so a walker that
/// skipped a directory would lose production coverage unnoticed.
#[test]
fn engine_sources_walk_every_subtree_and_only_rust_files() {
    let root = engine_sources::fixture(
        "walk",
        &[
            ("engine.rs", "root"),
            ("engine/alpha.rs", "alpha"),
            ("engine/alpha/inner.rs", "alpha inner"),
            ("engine/beta/one.rs", "beta one"),
            ("engine/beta/deeper/two.rs", "beta deeper two"),
            ("engine/beta/pairs.json", "{}"),
            ("lib.rs", "outside the engine"),
        ],
    );
    let sources = engine_sources::read_from(&root);
    let _ = std::fs::remove_dir_all(&root);
    let got: Vec<_> = sources
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("engine.rs", "root"),
            ("engine/alpha.rs", "alpha"),
            ("engine/alpha/inner.rs", "alpha inner"),
            ("engine/beta/deeper/two.rs", "beta deeper two"),
            ("engine/beta/one.rs", "beta one"),
        ]
    );
}

/// The production roster is the full one minus the files a parent pulls in as
/// `#[cfg(test)] mod NAME;`. Those files carry no attribute of their own, so a
/// guard cutting each file at `#[cfg(test)]` would read them whole.
#[test]
fn production_sources_drop_standalone_test_modules_and_nothing_else() {
    let root = engine_sources::fixture(
        "production",
        &[
            ("engine.rs", "mod alpha;\n"),
            (
                "engine/alpha.rs",
                "mod helper;\n\n#[cfg(test)]\nmod tests;\n",
            ),
            ("engine/alpha/helper.rs", "helper"),
            ("engine/alpha/tests.rs", "test only"),
            ("engine/beta.rs", "#[cfg(test)]\nmod other;\nmod tests;\n"),
            ("engine/beta/tests.rs", "production after all"),
            ("engine/beta/other.rs", "test only too"),
        ],
    );
    let production = engine_sources::production_of(engine_sources::read_from(&root));
    let _ = std::fs::remove_dir_all(&root);
    let names: Vec<_> = production.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "engine.rs",
            "engine/alpha.rs",
            "engine/alpha/helper.rs",
            "engine/beta.rs",
            "engine/beta/tests.rs",
        ]
    );

    let real: Vec<_> = engine_sources::production_of(engine_sources::read())
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let all: Vec<_> = engine_sources::read()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let dropped: Vec<_> = all.iter().filter(|name| !real.contains(name)).collect();
    let named = ["tests.rs", "/tests/", "/test_fixtures.rs"];
    let is_test = |name: &&String| named.iter().any(|part| name.contains(part));
    assert!(!dropped.is_empty(), "the walk found no test module");
    assert_eq!(dropped, all.iter().filter(is_test).collect::<Vec<_>>());
}

/// A `#[cfg(test)] mod tests;` that does not name `dir/tests.rs` must not drop
/// it: one nested in an inline module names `dir/inner/tests.rs`, and one
/// redirected by `#[path]` names the path's file. Where the parent's
/// declarations leave a file ambiguous it stays in, so a guard scans more
/// rather than less.
#[test]
fn production_sources_keep_a_file_a_nested_or_redirected_test_module_does_not_name() {
    let root = engine_sources::fixture(
        "ambiguous",
        &[
            ("engine.rs", "mod gamma;\nmod delta;\n"),
            (
                "engine/gamma.rs",
                "mod tests;\n\nmod inner {\n    #[cfg(test)]\n    mod tests;\n}\n",
            ),
            ("engine/gamma/tests.rs", "production"),
            (
                "engine/delta.rs",
                "#[path = \"tests.rs\"]\nmod checks;\n\n#[path = \"unit.rs\"]\n#[cfg(test)]\nmod tests;\n",
            ),
            ("engine/delta/tests.rs", "production through #[path]"),
            ("engine/delta/unit.rs", "test only, kept as ambiguous"),
        ],
    );
    let production = engine_sources::production_of(engine_sources::read_from(&root));
    let _ = std::fs::remove_dir_all(&root);
    let names: Vec<_> = production.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "engine.rs",
            "engine/delta.rs",
            "engine/delta/tests.rs",
            "engine/delta/unit.rs",
            "engine/gamma.rs",
            "engine/gamma/tests.rs",
        ]
    );
}

// ---- storage round-trip -----------------------------------------------------

#[test]
fn storage_round_trip() {
    let e = engine();
    // D23: an explicit project must name a live project row.
    e.project_create(&json!({ "name": "work" }))
        .expect("init work");
    let added = e
        .task_add(&json!({ "title": "hello world", "priority": "H", "project": "work" }))
        .expect("add");
    let short_id = added["short_id"].as_i64().unwrap();

    let listed = e.task_list(&json!({ "filter": "" })).expect("list");
    assert_eq!(listed["count"], 1);
    let t = &listed["tasks"][0];
    assert_eq!(t["short_id"], short_id);
    assert_eq!(t["title"], "hello world");
    assert_eq!(t["status"], "pending");
    assert_eq!(t["priority"], "H");
    assert_eq!(t["project"], "work");
}

/// #191: `task.add`'s result carried `id`/`short_id`/`status`/`project`/
/// `urgency`/`recurrence` and nothing else, so a caller had no way to verify
/// what the CLI's inline sugar scanner had actually done to the title it sent
/// — `add "Explain what due:friday means in the filter DSL"` silently ate the
/// word `due:friday` and invented a `due` date, and the `--json` result
/// looked identical to one where nothing had been touched. `title`, `due` and
/// `tags` are additive (D56 allows a result to grow, closed against a
/// declared shape) and are exactly the three fields inline sugar can mutate
/// or fabricate out of the title text.
#[test]
fn task_add_echoes_the_fields_its_own_title_can_silently_mutate() {
    let e = engine();
    let added = e
        .task_add(&json!({
            "title": "Explain what means in the filter DSL",
            "due": "2026-09-11T00:00:00Z",
            "tags": ["release"],
        }))
        .unwrap();
    assert_eq!(added["title"], "Explain what means in the filter DSL");
    assert_eq!(added["due"], "2026-09-11T00:00:00Z");
    assert_eq!(added["tags"], json!(["release"]));

    // The two optional fields are present-and-null/empty, not absent, when
    // nothing set them — the same "present" contract `task.get` already
    // gives, so a caller does not have to branch on key-existence.
    let bare = e.task_add(&json!({ "title": "bare" })).unwrap();
    assert_eq!(bare["title"], "bare");
    assert_eq!(bare["due"], Value::Null);
    assert_eq!(bare["tags"], json!([]));
}

// ---- lifecycle --------------------------------------------------------------

#[test]
fn lifecycle_start_stop_done() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let started = e.task_start(&json!({ "ref": sid })).unwrap();
    assert_eq!(started["status"], "active");

    let stopped = e.task_stop(&json!({ "ref": sid })).unwrap();
    assert_eq!(stopped["status"], "pending");

    let done = e.task_done(&json!({ "ref": sid })).unwrap();
    assert_eq!(done["status"], "done");
    assert!(done["completed"].is_string());
}

/// The whole transition table, every verb from every status, pinned here in
/// `tasqx-core`. Before this was a matrix it tried two cells (stop and start
/// on a done task), so widening `task_stop` to accept pending/backlog or
/// `task_done` to accept a terminal status survived this crate and was caught
/// only by fixtures in other crates.
#[test]
fn invalid_transition_returns_conflict() {
    type Verb = fn(&Engine, &Value) -> Result<Value, tasqx_core::ApiError>;
    let verbs: [(&str, Verb, &str); 5] = [
        ("start", Engine::task_start, "active"),
        ("stop", Engine::task_stop, "pending"),
        ("done", Engine::task_done, "done"),
        ("cancel", Engine::task_cancel, "cancelled"),
        ("reopen", Engine::task_reopen, "pending"),
    ];
    // (from, verbs that are allowed from it). Everything else is a conflict.
    // `start` on an active task is D105's idempotent observation.
    let table: [(&str, &[&str]); 5] = [
        ("backlog", &["cancel"]),
        ("pending", &["start", "done", "cancel"]),
        ("active", &["start", "stop", "done", "cancel"]),
        ("done", &["reopen"]),
        ("cancelled", &["reopen"]),
    ];

    for (from, allowed) in table {
        for (verb, call, lands_in) in verbs {
            let e = engine();
            // `wait` in the future is what parks a task in `backlog`.
            let add = if from == "backlog" {
                json!({ "title": "t", "wait": "2999-01-01T00:00:00Z" })
            } else {
                json!({ "title": "t" })
            };
            let sid = e.task_add(&add).unwrap()["short_id"].clone();
            let r = json!({ "ref": sid });
            match from {
                "active" => drop(e.task_start(&r).unwrap()),
                "done" => drop(e.task_done(&r).unwrap()),
                "cancelled" => drop(e.task_cancel(&r).unwrap()),
                _ => {}
            }
            assert_eq!(
                e.task_get(&r).unwrap()["status"],
                from,
                "fixture must actually be {from}"
            );

            let got = call(&e, &r);
            if allowed.contains(&verb) {
                assert!(got.is_ok(), "{verb} from {from} must be allowed: {got:?}");
                assert_eq!(
                    e.task_get(&r).unwrap()["status"],
                    lands_in,
                    "{verb} from {from}"
                );
            } else {
                let err = got.expect_err(&format!("{verb} from {from} must be refused"));
                assert_eq!(err.code, ErrorCode::Conflict, "{verb} from {from}");
                assert_eq!(
                    e.task_get(&r).unwrap()["status"],
                    from,
                    "a refused {verb} changes nothing"
                );
            }
        }
    }
}

#[test]
fn start_autostops_previous_active() {
    // D6: single active by default.
    let e = engine();
    let a = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "b" })).unwrap()["short_id"].clone();

    e.task_start(&json!({ "ref": a })).unwrap();
    e.task_start(&json!({ "ref": b })).unwrap();

    // Exactly one active task, and it is b.
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM tasks WHERE status='active'"),
        1
    );
    let a_status: String = e
        .conn()
        .query_row(
            "SELECT status FROM tasks WHERE short_id = ?1",
            params![a.as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(a_status, "pending");
}

#[test]
fn wait_in_future_starts_in_backlog() {
    let e = engine();
    let r = e
        .task_add(&json!({ "title": "later", "wait": "2999-01-01T00:00:00Z" }))
        .unwrap();
    assert_eq!(r["status"], "backlog");
}

// ---- the same-transaction event-log invariant -------------------------------

/// Two handlers out of the twenty-three Engine methods that open a mutation
/// transaction. The name used to promise "every mutation", which is what let
/// `dependency.add` and `dependency.remove` ship with no event assertion
/// anywhere in the workspace — a test that claims a surface it never walks
/// stops anyone looking for the gap. The whole-surface floor lives in
/// `every_handler_that_opens_a_mutation_also_appends_an_event` below, which now
/// reaches all twenty-three; it read six of the eight engine files until a doc
/// audit found the comment claiming otherwise. The per-op payload assertions
/// live beside the behaviour they belong to.
#[test]
fn task_add_and_task_start_each_write_exactly_one_event() {
    let e = engine();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 0);

    e.task_add(&json!({ "title": "t" })).unwrap();
    // task.add => exactly one event, of op 'add' on entity 'task'.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 1);
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM events WHERE entity='task' AND op='add'"
        ),
        1
    );

    // A single start (no other active task) => exactly one more event.
    let sid = 1i64;
    e.task_start(&json!({ "ref": sid })).unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 2);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events WHERE op='start'"), 1);
}

#[test]
fn failed_mutation_leaves_no_event() {
    let e = engine();
    let before = count(&e, "SELECT COUNT(*) FROM events");
    let tasks_before = count(&e, "SELECT COUNT(*) FROM tasks");

    // A mutation that fails validation (nonexistent ref) writes nothing.
    let err = e.task_start(&json!({ "ref": 999 })).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);

    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), tasks_before);
}

#[test]
fn rolled_back_transaction_couples_state_and_event() {
    // Directly demonstrate the coupling: within one transaction we insert a
    // task AND its event, then roll back (drop without commit). Both vanish.
    let e = engine();
    {
        let tx = e.conn().unchecked_transaction().unwrap();
        let short_id = storage::alloc_short_id(&tx).unwrap();
        tx.execute(
            "INSERT INTO tasks (id, short_id, title, status, urgency, tracked_seconds, rev, created, modified) \
             VALUES ('rollback-id', ?1, 'doomed', 'pending', 0, 0, 1, 'now', 'now')",
            params![short_id],
        )
        .unwrap();
        storage::insert_event(
            &tx,
            tasqx_core::Entity::Task,
            "rollback-id",
            "add",
            &json!({}),
        )
        .unwrap();
        // Both rows exist inside the tx...
        let n: i64 = tx
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        // ...tx dropped here without commit => rollback.
    }
    // Nothing survived: state and history rolled back together.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), 0);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 0);

    // And a committed transaction keeps exactly one of each.
    e.task_add(&json!({ "title": "kept" })).unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), 1);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 1);
}

// ---- end-to-end envelope ----------------------------------------------------

#[test]
fn envelope_end_to_end() {
    let e = engine();

    // project.create
    let resp = handle_envelope(
        &e,
        r#"{"tasqx":"1","id":"p1","method":"project.create","params":{"name":"work.tasqx"}}"#,
    );
    assert_eq!(resp["tasqx"], "1");
    assert_eq!(resp["id"], "p1");
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["result"]["name"], "work.tasqx");

    // task.add
    let resp = handle_envelope(
        &e,
        r#"{"tasqx":"1","id":"t1","method":"task.add","params":{"title":"Ship v1","project":"work.tasqx","priority":"H","tags":["release"]}}"#,
    );
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["result"]["status"], "pending");
    let sid = resp["result"]["short_id"].as_i64().unwrap();

    // a second task, so we can prove auto-stop
    let resp2 = handle_envelope(
        &e,
        r#"{"tasqx":"1","id":"t2","method":"task.add","params":{"title":"Second"}}"#,
    );
    let sid2 = resp2["result"]["short_id"].as_i64().unwrap();

    // task.list (filter subset: project + tag)
    let resp = handle_envelope(
        &e,
        r#"{"tasqx":"1","id":"q1","method":"task.list","params":{"filter":"project:work.tasqx +release status:pending"}}"#,
    );
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["result"]["count"], 1);
    assert_eq!(resp["result"]["tasks"][0]["short_id"], sid);

    // task.start on the first, then start the second => first auto-stops.
    let _ = handle_envelope(
        &e,
        &format!(r#"{{"tasqx":"1","id":"s1","method":"task.start","params":{{"ref":{sid}}}}}"#),
    );
    let start2 = handle_envelope(
        &e,
        &format!(r#"{{"tasqx":"1","id":"s2","method":"task.start","params":{{"ref":{sid2}}}}}"#),
    );
    assert_eq!(start2["result"]["status"], "active");

    // The first task is back to pending (auto-stopped).
    let list_active = handle_envelope(
        &e,
        r#"{"tasqx":"1","id":"q2","method":"task.list","params":{"filter":"status:active"}}"#,
    );
    assert_eq!(list_active["result"]["count"], 1);
    assert_eq!(list_active["result"]["tasks"][0]["short_id"], sid2);

    // task.done on the first => done, unblocked present (trivially empty).
    let done = handle_envelope(
        &e,
        &format!(r#"{{"tasqx":"1","id":"d1","method":"task.done","params":{{"ref":{sid}}}}}"#),
    );
    assert_eq!(done["result"]["status"], "done");
    assert!(done["result"]["unblocked"].is_array());
    assert_eq!(done["result"]["unblocked"].as_array().unwrap().len(), 0);
}

#[test]
fn unsupported_version_envelope() {
    let e = engine();
    let resp = handle_envelope(
        &e,
        r#"{"tasqx":"2","id":"x","method":"task.list","params":{}}"#,
    );
    assert_eq!(resp["ok"], false);
    assert_eq!(resp["error"]["code"], "unsupported_version");
}

#[test]
fn unknown_method_is_bad_request() {
    let e = engine();
    let err = dispatch(&e, "task.teleport", &json!({})).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
}

#[test]
fn engine_mutation_rolls_back_state_and_event_together() {
    // Force a fault AFTER the first write *inside* an engine mutation: task_add
    // advances the meta counter (alloc_short_id) and then INSERTs the task. By
    // rewinding the counter to a short_id that already exists, the task INSERT
    // trips UNIQUE(short_id) *after* the counter write — proving the whole
    // mutation (counter + state + event) rolls back as one unit, against real
    // engine code rather than hand-written SQL.
    let e = engine();
    e.task_add(&json!({ "title": "first" })).unwrap(); // short_id 1, counter -> 2

    let tasks_before = count(&e, "SELECT COUNT(*) FROM tasks");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    // Rewind so the next add re-mints short_id 1 => UNIQUE clash mid-transaction.
    e.conn()
        .execute("UPDATE meta SET value = 1 WHERE key = 'next_short_id'", [])
        .unwrap();

    let err = e.task_add(&json!({ "title": "doomed" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal); // UNIQUE violation => storage error

    // Nothing partial survived: no new task, no new event, and the counter
    // itself rolled back to 1 (not the incremented 2).
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), tasks_before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
    let counter: i64 = e
        .conn()
        .query_row(
            "SELECT value FROM meta WHERE key = 'next_short_id'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(counter, 1);
}

// ---- task.modify status is not a lifecycle backdoor -------------------------

#[test]
fn modify_status_only_permits_cancel() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    // Arbitrary lifecycle jumps via modify are rejected — no backdoor around
    // the start/stop/done state machine.
    let bad = e
        .task_modify(&json!({ "ref": sid, "set": { "status": "active" } }))
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadRequest);
    let bad2 = e
        .task_modify(&json!({ "ref": sid, "set": { "status": "done" } }))
        .unwrap_err();
    assert_eq!(bad2.code, ErrorCode::BadRequest);

    // Cancellation is the one sanctioned status edit (DESIGN §7).
    let ok = e
        .task_modify(&json!({ "ref": sid, "set": { "status": "cancelled" } }))
        .unwrap();
    assert!(ok["_rev"].is_i64());
    let st: String = e
        .conn()
        .query_row(
            "SELECT status FROM tasks WHERE short_id = ?1",
            params![sid.as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(st, "cancelled");

    // Cancelling an already-terminal task is a conflict.
    let conflict = e
        .task_modify(&json!({ "ref": sid, "set": { "status": "cancelled" } }))
        .unwrap_err();
    assert_eq!(conflict.code, ErrorCode::Conflict);
}

#[test]
fn modify_cancel_closes_active_interval() {
    // Cancelling a running task must close its open interval and clear
    // active_since, exactly as stop/done do — leaving no orphan `active` state.
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid })).unwrap();

    e.task_modify(&json!({ "ref": sid, "set": { "status": "cancelled" } }))
        .unwrap();

    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM tasks WHERE status='active'"),
        0
    );
    let active_since: Option<String> = e
        .conn()
        .query_row(
            "SELECT active_since FROM tasks WHERE short_id = ?1",
            params![sid.as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    assert!(active_since.is_none());
}

// ---- B1: backlog -> pending when the wait/scheduled instant passes ----------

/// DESIGN's `backlog --> pending: wait/schedule reached` transition, from the
/// only angle a user has: what the read surfaces say. A task parked behind a
/// future `wait` was invisible forever — moving the wait into the past left it
/// in `backlog`, out of the default view, with no verb able to release it.
#[test]
fn a_passed_wait_releases_the_task_to_pending() {
    let e = engine();
    let sid = e
        .task_add(&json!({ "title": "waiter", "wait": "2999-01-01T00:00:00Z" }))
        .unwrap()["short_id"]
        .clone();

    e.task_modify(&json!({ "ref": sid, "set": { "wait": "2020-01-01T00:00:00Z" } }))
        .unwrap();

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(
        got["status"], "pending",
        "task.get must report the released status"
    );

    let listed = e.task_list(&json!({ "filter": "" })).unwrap();
    assert_eq!(
        listed["tasks"][0]["status"], "pending",
        "task.list must agree with task.get"
    );

    // And it must be startable — the guard reads the same status the user sees.
    assert_eq!(
        e.task_start(&json!({ "ref": sid })).unwrap()["status"],
        "active"
    );
}

/// A future `scheduled` holds the task in the backlog just like `wait` does,
/// and neither release happens while the instant is still ahead.
#[test]
fn a_future_scheduled_still_holds_the_task_in_backlog() {
    let e = engine();
    let sid = e
        .task_add(&json!({ "title": "soon", "scheduled": "2999-01-01T00:00:00Z" }))
        .unwrap()["short_id"]
        .clone();
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "backlog"
    );

    e.task_modify(&json!({ "ref": sid, "set": { "scheduled": "2020-01-01T00:00:00Z" } }))
        .unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "pending"
    );
}

/// #157, amending D29: `task.modify <ref> {set:{wait:<future>}}` on an
/// already-`pending` task used to print the new value and change nothing
/// else — the task stayed fully visible in `list` for the whole deferred
/// span, unlike `task.add` with the identical `wait`, which parks the task in
/// `backlog` immediately. `task.modify` itself never touches the `status`
/// column (see its handler); this closes purely by extending the read-side
/// derivation every load already goes through, so no new write path exists.
#[test]
fn a_future_wait_set_by_modify_parks_an_already_pending_task_in_backlog() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "modwait" })).unwrap()["short_id"].clone();
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "pending",
        "no wait yet: an ordinary pending task"
    );

    e.task_modify(&json!({ "ref": sid, "set": { "wait": "2999-01-01T00:00:00Z" } }))
        .unwrap();

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(
        got["status"], "backlog",
        "task.get must report the same status `add` would have given this wait"
    );

    let listed = e.task_list(&json!({ "filter": "status:pending" })).unwrap();
    assert_eq!(
        listed["count"], 0,
        "task.list must agree with task.get: not in the pending set any more"
    );

    // Clearing the wait releases it again — the derivation is total, not a
    // one-way trapdoor.
    e.task_modify(&json!({ "ref": sid, "set": { "wait": Value::Null } }))
        .unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "pending"
    );
}

// ---- tasqx audit #174 (D69 gap): resolved-value echo on add/modify ---------

/// `task.modify` used to answer only `{short_id, _rev}` — nothing said what
/// the ambiguous text the caller sent (`due:"tomorrow"`, `estimate:"90m"`)
/// actually resolved to, so verifying a write cost a second `task.get` round
/// trip. The result must now carry a `set` map of the RESOLVED values it
/// stored, not the raw strings the caller sent.
#[test]
fn task_modify_echoes_the_resolved_values_it_wrote() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let result = e
        .task_modify(&json!({
            "ref": sid,
            "set": { "due": "tomorrow", "estimate": "90m" },
        }))
        .unwrap();

    // Untouched by this fix: the pre-existing keys must still be there.
    assert_eq!(result["short_id"], sid);
    assert_eq!(result["_rev"], 2);

    let set = &result["set"];
    // `estimate` deterministically resolves to ISO-8601, so the resolved form
    // is checkable byte-for-byte regardless of when the test runs.
    assert_eq!(
        set["estimate"], "PT90M",
        "estimate must be echoed as the resolved ISO-8601 duration, not the raw \"90m\": {result}"
    );
    // `due` is relative to wall-clock `now`, so pin down only what a caller
    // could not have predicted from the raw text: it is a resolved instant,
    // not the literal word sent.
    let due = set["due"].as_str().expect("due must be a resolved string");
    assert_ne!(
        due, "tomorrow",
        "the caller's raw text must not be echoed back verbatim: {result}"
    );
    assert!(
        due.contains('T') && due.ends_with('Z'),
        "due must be an RFC3339 instant: {due}"
    );

    // Only the fields this call actually named appear in `set` — it is not a
    // dump of the whole task.
    assert_eq!(
        set.as_object().unwrap().len(),
        2,
        "set must carry exactly the fields this call wrote: {result}"
    );
}

/// `task.add`'s result named `status` but never the `scheduled` value that
/// decided it — `status: "backlog"` with no way to check what the ambiguous
/// date behind it actually parsed to. Additive per D56, the same move D85
/// already made for `due`.
#[test]
fn task_add_echoes_the_resolved_scheduled_value() {
    let e = engine();
    let result = e
        .task_add(&json!({ "title": "date echo probe", "scheduled": "2999-01-01T00:00:00Z" }))
        .unwrap();

    assert_eq!(result["status"], "backlog");
    assert_eq!(
        result["scheduled"], "2999-01-01T00:00:00Z",
        "task.add must echo the resolved scheduled it stored: {result}"
    );
}

/// The recurrence spawn computes the same rule on the shifted timestamps, so it
/// must reach the same answer: an instance whose shifted `wait` has already
/// passed is actionable, not parked.
#[test]
fn a_spawned_instance_is_parked_or_released_by_its_shifted_wait() {
    // `next_after` collapses missed slots, so the spawned `due` always lands
    // within one day *after* now. The wait rides along at the same offset, so
    // the offset alone decides the answer — no wall clock in the assertion.
    for (wait, expect) in [
        ("2020-01-08T12:00:00Z", "pending"),
        ("2020-01-15T12:00:00Z", "backlog"),
    ] {
        let e = engine();
        let sid = e
            .task_add(&json!({
                "title": "daily",
                "due": "2020-01-10T12:00:00Z",
                "recurrence": "every 1 days",
            }))
            .unwrap()["short_id"]
            .clone();
        // `wait` is due-2d in the first case, due+5d in the second — the
        // latter is `wait` AFTER `due`, which `task.add` now refuses (#141:
        // it hides a task past its own deadline). This fixture is not
        // exercising that refusal; it is exercising what the SPAWN carries
        // forward once the offset already exists on a task, the same way
        // `store_with_an_unrecognized_status` (reports/summary_tests.rs) reaches a
        // shape no current writer can produce — so it is written directly,
        // bypassing the guard, rather than through `task.add`.
        e.conn()
            .execute(
                "UPDATE tasks SET wait = ?1 WHERE short_id = ?2",
                params![wait, sid.as_i64().unwrap()],
            )
            .unwrap();
        e.task_done(&json!({ "ref": sid })).unwrap();

        let listed = e
            .task_list(&json!({ "filter": format!("status:{expect}") }))
            .unwrap();
        assert_eq!(listed["count"], 1, "wait {wait} => {expect}, got {listed}");
    }
}

// ---- H1: a present param of the wrong JSON type is refused, not ignored -----

/// THE BLOCKER, and the reason this whole family is one decision rather than
/// ten fixes: `expected_rev` was read with `.and_then(Value::as_i64)`, so a
/// stringified number — exactly what a JavaScript client sends — made the
/// optimistic-concurrency guard evaporate and the write proceed. A guard that
/// fails open is worse than no guard, because the caller believes it holds.
#[test]
fn a_stringified_expected_rev_conflicts_rather_than_overwriting() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "original" })).unwrap()["short_id"].clone();
    e.task_modify(&json!({ "ref": sid, "set": { "title": "bump" } }))
        .unwrap();

    let err = e
        .task_modify(&json!({ "ref": sid, "set": { "title": "LOST UPDATE" }, "expected_rev": "1" }))
        .expect_err("a stringified expected_rev must not silently skip the guard");
    assert_eq!(err.code, ErrorCode::BadRequest, "got {err:?}");
    assert!(
        err.message.contains("expected_rev"),
        "message must name the param: {}",
        err.message
    );

    // The write must not have landed.
    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(got["title"], "bump", "the stale write overwrote the title");
    assert_eq!(got["_rev"], 1_i64 + 1);
}

/// An integer `expected_rev` keeps working on both sides — the guard must not
/// become stricter about the type it was always documented to take.
#[test]
fn an_integer_expected_rev_still_guards_and_still_passes() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_modify(&json!({ "ref": sid, "set": { "title": "two" } }))
        .unwrap();

    let stale = e
        .task_modify(&json!({ "ref": sid, "set": { "title": "x" }, "expected_rev": 1 }))
        .expect_err("stale rev must conflict");
    assert_eq!(stale.code, ErrorCode::Conflict);

    e.task_modify(&json!({ "ref": sid, "set": { "title": "three" }, "expected_rev": 2 }))
        .expect("a matching expected_rev must still succeed");
}

/// Every other instance of the same shape, driven through the real handlers.
/// Each pair is (method, params) where the params carry ONE wrong-typed value;
/// each must be a `bad_request` naming that param rather than a silent default.
#[test]
fn a_wrong_typed_param_is_a_bad_request_naming_it() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let cases: Vec<(&str, serde_json::Value, &str)> = vec![
        // A non-string filter used to become the EMPTY filter, matching everything.
        ("task.list", json!({ "filter": 5 }), "filter"),
        ("report.summary", json!({ "filter": true }), "filter"),
        // A limit of the wrong type used to be dropped, returning every row.
        ("task.list", json!({ "limit": "2" }), "limit"),
        ("task.list", json!({ "limit": -1 }), "limit"),
        ("task.list", json!({ "limit": 2.7 }), "limit"),
        ("event.list", json!({ "limit": "5" }), "limit"),
        // `sort:"urgency"` (a bare string) used to leave the rows unsorted.
        ("task.list", json!({ "sort": "urgency" }), "sort"),
        // A non-string group_by used to fall back to the first summary key.
        ("report.summary", json!({ "group_by": 3 }), "group_by"),
        // "true" is not true: these three all silently meant `false`.
        (
            "project.list",
            json!({ "include_archived": "true" }),
            "include_archived",
        ),
        ("task.start", json!({ "ref": sid, "keep": "yes" }), "keep"),
        ("report.summary", json!({ "all": 1 }), "all"),
        // opt_str_array dropped a non-array, a non-string entry and an empty
        // string — and its two callers disagreed about which of those mattered.
        ("task.add", json!({ "title": "x", "tags": "home" }), "tags"),
        (
            "task.add",
            json!({ "title": "x", "tags": ["ok", 7] }),
            "tags",
        ),
        (
            "task.add",
            json!({ "title": "x", "tags": ["ok", ""] }),
            "tags",
        ),
        ("tag.add", json!({ "ref": sid, "tags": "home" }), "tags"),
        ("tag.add", json!({ "ref": sid, "tags": [7] }), "tags"),
        // A non-string ref, and a non-object `set`.
        ("task.modify", json!({ "ref": sid, "set": [] }), "set"),
        ("store.import", json!({ "tasks": {} }), "tasks"),
    ];

    for (method, params, key) in cases {
        let err = dispatch(&e, method, &params)
            .err()
            .unwrap_or_else(|| panic!("{method} {params} must be refused, not silently defaulted"));
        assert_eq!(
            err.code,
            ErrorCode::BadRequest,
            "{method} {params} => {err:?}"
        );
        assert!(
            err.message.contains(key),
            "{method} {params}: message must name `{key}`, got {}",
            err.message
        );
    }
}

/// Absent must stay absent. A stricter gate that turned optional params into
/// required ones would break every existing caller, so the defaults are pinned.
#[test]
fn an_absent_param_keeps_its_default() {
    let e = engine();
    e.task_add(&json!({ "title": "a" })).unwrap();
    let sid = e.task_add(&json!({ "title": "b" })).unwrap()["short_id"].clone();

    assert_eq!(e.task_list(&json!({})).unwrap()["count"], 2);
    e.task_start(&json!({ "ref": sid })).expect("keep absent");
    e.project_list(&json!({})).expect("include_archived absent");
    e.report_summary(&json!({})).expect("group_by/all absent");
    e.event_list(&json!({})).expect("limit absent");
    e.task_modify(&json!({ "ref": sid, "set": { "title": "b2" } }))
        .expect("expected_rev absent");
    // An explicit null is how a JS client spells "no value" — still absent.
    e.task_modify(&json!({ "ref": sid, "set": { "title": "b3" }, "expected_rev": null }))
        .expect("an explicit null expected_rev stays absent");
    assert_eq!(e.task_list(&json!({ "limit": null })).unwrap()["count"], 2);
}

/// D33. A misspelled params key was accepted and silently ignored, which on a
/// WRITE discards intent unfalsifiably: `task.add {"prioritee":"H"}` answered
/// `ok:true` and created a task with `priority: null`, and nothing anywhere
/// recorded that a priority had been asked for. Reads were the same story one
/// step milder (`limitt` returned an unlimited page that looks exactly like a
/// limited one).
///
/// Enforced at `dispatch`, the one seam every surface shares, so no method can
/// forget to check — the D31 "structurally unrepresentable" move applied to the
/// key set.
#[test]
fn an_unknown_params_key_is_refused_and_names_itself() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    let sid = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();

    let cases = [
        (
            "task.add",
            json!({ "title": "b", "prioritee": "H" }),
            "prioritee",
            "priority",
        ),
        ("task.list", json!({ "limitt": 2 }), "limitt", "limit"),
        ("event.list", json!({ "bogus": 1 }), "bogus", "limit"),
        (
            "task.modify",
            json!({ "ref": sid, "set": { "title": "x" }, "expect_rev": 1 }),
            "expect_rev",
            "expected_rev",
        ),
        (
            "report.summary",
            json!({ "groupby": "status" }),
            "groupby",
            "group_by",
        ),
        (
            "project.create",
            json!({ "name": "x", "desc": "y" }),
            "desc",
            "description",
        ),
        ("store.export", json!({ "filtr": "" }), "filtr", "filter"),
        (
            "tag.add",
            json!({ "ref": sid, "tag": ["x"] }),
            "tag",
            "tags",
        ),
        (
            "task.start",
            json!({ "ref": sid, "kep": true }),
            "kep",
            "keep",
        ),
        (
            "core.capabilities",
            json!({ "anything": 1 }),
            "anything",
            "no params",
        ),
    ];

    for (method, params, bad, hint) in cases {
        let err = dispatch(&e, method, &params).err().unwrap_or_else(|| {
            panic!("{method} {params}: an unknown key must be refused, not ignored")
        });
        assert_eq!(
            err.code,
            ErrorCode::BadRequest,
            "{method} {params} => {err:?}"
        );
        assert!(
            err.message.contains(bad),
            "message must name `{bad}`: {}",
            err.message
        );
        assert!(
            err.message.contains(hint),
            "message must list the accepted set (expected `{hint}` in it): {}",
            err.message
        );
    }

    // The write really did not happen: the refusal is not cosmetic.
    assert_eq!(e.task_list(&json!({})).unwrap()["count"], 1);
}

/// D12 requires an export from a NEWER tasqx to stay readable by an older
/// binary, so the gate stops at the request surface: `store.import`'s params
/// object IS a data document, and a top-level key this build has never heard of
/// is a future field, not a typo. The required `tasks` key is what keeps that
/// tolerance safe — a misspelled `taskss` is still refused, by absence.
#[test]
fn the_import_document_tolerates_a_future_key_but_still_needs_tasks() {
    let e = engine();
    let payload = json!({
        "tasks": [{ "id": "019f6a0f-99df-7000-8000-000000000001", "short_id": 1, "title": "t" }],
        "dropped_dependencies": 0,
        "exported_by": "tasqx 2.0",
    });
    let r = dispatch(&e, "store.import", &payload).expect("a newer export must stay importable");
    assert_eq!(r["imported"], 1);

    let err = dispatch(&e, "store.import", &json!({ "taskss": [] })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("tasks"), "{}", err.message);
}

/// P1c — every per-task import error must name the task it came from.
///
/// `import_field`'s doc comment states why it exists: import processes many
/// tasks per request, so an error that does not name one does not say which of
/// a thousand exported rows to edit. Three fields — `estimate`, `recurrence`
/// and `remind` — called their extractor OUTSIDE the wrapper, so the PARSE
/// error for those fields kept the prefix while the EMPTY-STRING error for the
/// same field lost it. One field, two error paths, two different answers about
/// which task is broken.
///
/// The field list is DERIVED from `IMPORT_TASK_KEYS` (D30) rather than typed
/// here. A hand-written list is the shape that let three fields skip the
/// wrapper unnoticed in the first place, and it would let the fourth do the
/// same: a new key added to the export gate arrives in this test automatically.
///
/// The assertion is conditional by design — a key whose empty string is
/// legitimately ACCEPTED (or ignored, like the derived ones the gate lists so
/// it can tell "ignored" from "unknown") simply produces no error to inspect,
/// and no exemption list is needed to say so. What is guarded is the
/// implication: IF the field refuses, it names the task. The floor below stops
/// the guard from passing vacuously if a refactor made every field silent.
#[test]
fn every_import_field_error_names_its_task() {
    // `id` is the one recorded exception, and structurally so rather than by
    // taste: it is the value the prefix is BUILT from, so an error about `id`
    // itself has no task name to carry. It says so in its own words instead.
    const NAMES_NO_TASK: &str = "id";

    let mut refused = 0;
    for key in tasqx_core::engine::IMPORT_TASK_KEYS {
        if *key == NAMES_NO_TASK {
            continue;
        }
        let e = engine();
        // A minimal VALID task, with the field under test overwritten by the
        // empty string — the input D35 ruled is a value the caller sent, and
        // the one whose refusal was skipping the wrapper.
        let mut task = json!({ "id": "t1", "short_id": 1, "title": "A" });
        task[*key] = json!("");
        let r = dispatch(&e, "store.import", &json!({ "tasks": [task] }));
        let Err(err) = r else { continue };
        refused += 1;
        assert!(
            err.message.contains("task t1"),
            "`{key}` refused an empty string without naming the task to edit: {}",
            err.message
        );
    }
    // Every text-scanning or table-driven guard's failure mode is matching
    // nothing. At the time of writing thirteen keys refuse; the floor is set
    // below that so adding a permissive key is not a test failure, while
    // gutting the refusals is.
    assert!(
        refused >= 10,
        "expected most import fields to refuse an empty string, got {refused}"
    );
}

/// P1c, the half that pins the fix rather than the symptom: for the three
/// fields that had two error paths, BOTH must carry the prefix.
///
/// The empty-string path was the broken one and the parse path was fine, so a
/// test of either alone agrees with the bug. This is the twin rule: one field,
/// two ways to be wrong, both asserted.
#[test]
fn a_bad_value_and_an_empty_value_name_the_task_alike() {
    for (key, unparseable) in [
        ("estimate", "3 fortnights"),
        ("recurrence", "every blue moon"),
        ("remind", "sometime"),
    ] {
        for value in ["", unparseable] {
            let e = engine();
            let mut task = json!({ "id": "t1", "short_id": 1, "title": "A" });
            task[key] = json!(value);
            let err = dispatch(&e, "store.import", &json!({ "tasks": [task] }))
                .expect_err(&format!("`{key}` = {value:?} must be refused"));
            assert!(
                err.message.contains("task t1"),
                "`{key}` = {value:?} must name the task: {}",
                err.message
            );
            assert!(
                err.message.contains(key),
                "`{key}` = {value:?} must name the field: {}",
                err.message
            );
        }
    }
}

// ---- tag normalisation (D172) ------------------------------------------------

/// D172: a tag is stored lowercased, whichever door it came through, so `Perf`
/// and `perf` are one tag. The response, the stored set and the event payload
/// all carry the normalised name — the event is what `undo` replays from.
#[test]
fn every_tag_write_door_stores_the_lowercased_name() {
    let e = engine();
    let task = e
        .task_add(&json!({ "title": "t", "tags": ["Release"] }))
        .expect("add");
    assert_eq!(task["tags"], json!(["release"]), "task.add response");
    let out = e
        .tag_add(&json!({ "ref": task["short_id"].clone(), "tags": ["Perf", "ÜNÏ"] }))
        .expect("tag.add");
    assert_eq!(out["tags"], json!(["perf", "release", "ünï"]));
    assert_eq!(
        tag_events(&e, &task["short_id"])[0]["payload"]["tags"],
        json!(["perf", "ünï"]),
        "the event must record what was stored, or undo replays a name that does not exist"
    );

    // tag.remove looks the name up normalised too.
    let out = e
        .tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["PERF"] }))
        .expect("tag.remove finds `perf` under `PERF`");
    assert_eq!(out["removed"], json!(["perf"]));

    // store.import, through an export whose tag was spelled in capitals.
    let mut doc = e.store_export(&json!({})).expect("export");
    doc["tasks"][0]["tags"] = json!(["Imported"]);
    e.store_import(&doc).expect("import");
    assert_eq!(
        e.task_get(&json!({ "ref": task["short_id"].clone() }))
            .unwrap()["tags"],
        json!(["imported"])
    );
}

/// D172: whitespace inside a tag is refused on every write door, naming the
/// tag, and nothing is written.
#[test]
fn a_tag_containing_whitespace_is_refused_on_every_write_door() {
    let e = engine();
    let err = e
        .task_add(&json!({ "title": "t", "tags": ["has space"] }))
        .expect_err("task.add");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(err.message.contains("has space"), "{}", err.message);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), 0);

    let task = e.task_add(&json!({ "title": "t" })).expect("add");
    let err = e
        .tag_add(&json!({ "ref": task["short_id"].clone(), "tags": ["ok", "has\tspace"] }))
        .expect_err("tag.add");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(err.message.contains("has\\tspace"), "{}", err.message);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tags"), 0, "all-or-nothing");

    let mut doc = e.store_export(&json!({})).expect("export");
    doc["tasks"][0]["tags"] = json!(["has space"]);
    let err = e.store_import(&doc).expect_err("store.import");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(err.message.contains("has space"), "{}", err.message);
}

/// D172: the filter DSL compares against the normalised form, so `+Perf`
/// selects a task tagged `perf`.
#[test]
fn a_filter_tag_term_is_lowercased_before_it_matches() {
    let e = engine();
    e.task_add(&json!({ "title": "t", "tags": ["upper"] }))
        .expect("add");
    for filter in ["+UPPER", "+Upper"] {
        let listed = e.task_list(&json!({ "filter": filter })).unwrap();
        assert_eq!(listed["tasks"].as_array().unwrap().len(), 1, "{filter}");
    }
    let listed = e.task_list(&json!({ "filter": "-UPPER" })).unwrap();
    assert_eq!(listed["tasks"].as_array().unwrap().len(), 0);
}

// ---- tag.remove (D52) -------------------------------------------------------

/// A task carrying `api` and `release`, and the `{ref: …}` value every test
/// below re-reads it with.
fn tagged_task(e: &Engine) -> (Value, Value) {
    let task = e.task_add(&json!({ "title": "tagged" })).expect("add");
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.tag_add(&json!({ "ref": task["short_id"].clone(), "tags": ["api", "release"] }))
        .expect("tag.add");
    (task, by_ref)
}

/// The `tag.*` events on one task, newest first.
fn tag_events(e: &Engine, short_id: &Value) -> Vec<Value> {
    let listed = e
        .event_list(&json!({ "ref": short_id.clone() }))
        .expect("event.list");
    listed["events"]
        .as_array()
        .expect("event.list returns an events array")
        .iter()
        .filter(|ev| ev["op"].as_str().is_some_and(|op| op.starts_with("tag.")))
        .cloned()
        .collect()
}

/// The happy path, and the two facts the response has to carry: what is LEFT
/// (so the caller does not re-read) and what WENT (so `#42 tags: +release` is
/// distinguishable from the same line printed by a call that removed nothing).
///
/// The event is asserted here for the same reason `dependency_add` has its own
/// test above the whole-surface scan: the scan only sees that the source
/// contains `insert_event(`, so it cannot notice the op landing on the wrong row
/// or under the wrong name, and `tag.remove` reaching the log as `tag.add` would
/// make the audit trail claim the opposite of what happened.
#[test]
fn tag_remove_drops_the_tag_reports_both_sides_and_logs_one_event() {
    let e = engine();
    let (task, by_ref) = tagged_task(&e);
    let rev_before = e.task_get(&by_ref).unwrap()["_rev"].as_i64().unwrap();

    let out = e
        .tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");

    assert_eq!(out["tags"], json!(["release"]), "the set that remains");
    assert_eq!(out["removed"], json!(["api"]), "what this call took away");
    assert_eq!(out["short_id"], task["short_id"]);
    assert_eq!(
        e.task_get(&by_ref).unwrap()["tags"],
        json!(["release"]),
        "the removal must be in the store, not only in the response"
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["_rev"],
        json!(rev_before + 1),
        "a real edit must bump `rev`, or a client's expected_rev is stale-safe by accident"
    );

    let logged = tag_events(&e, &task["short_id"]);
    assert_eq!(
        logged.len(),
        2,
        "add then remove => two edits, got {logged:#?}"
    );
    assert_eq!(logged[0]["op"], "tag.remove");
    assert_eq!(logged[0]["entity"], "task");
    assert_eq!(logged[0]["entity_id"], task["id"]);
    assert_eq!(logged[0]["payload"]["tags"], json!(["api"]));
}

/// D52(a). The refusal, and the whole reason `tag.remove` does not copy
/// `dependency.remove`'s no-op-answers-ok shape: `untag 42 blockign` states an
/// intent, and an `ok` carrying a tag set that still holds `blocking` is
/// indistinguishable from success. The message must therefore name the tag the
/// task does NOT have and the ones it does — a refusal that only says "no" sends
/// the caller to `tasqx show` to find their own typo.
///
/// The `not_found` code is asserted, not just the error-ness: it is what the CLI
/// turns into exit 4, which is the only thing a script can branch on.
#[test]
fn removing_a_tag_the_task_lacks_is_not_found_and_names_both_sides() {
    let e = engine();
    let (task, by_ref) = tagged_task(&e);
    let rev_before = e.task_get(&by_ref).unwrap()["_rev"].clone();
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["blockign"] }))
        .expect_err("a tag the task does not carry may not answer ok");

    assert_eq!(err.code, ErrorCode::NotFound, "{}", err.message);
    assert!(
        err.message.contains("blockign"),
        "the refusal must name the tag that was asked for: {}",
        err.message
    );
    assert!(
        err.message.contains("api") && err.message.contains("release"),
        "the refusal must name the tags the task DOES have, or the typo stays hidden: {}",
        err.message
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["tags"],
        json!(["api", "release"]),
        "a refused removal must leave every tag in place"
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["_rev"],
        rev_before,
        "a refused removal bumped `rev`, invalidating a client's expected_rev for nothing"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a refused removal appended an event the daemon would push as a change"
    );
}

/// D52(b). All-or-nothing: one unknown tag in the list takes the whole call
/// down, and the tags that WERE there are still there afterwards. Without the
/// pre-check inside the transaction the loop would delete `api`, hit nothing for
/// `blockign`, and commit a half-applied removal at `ok` — leaving the caller to
/// work out which half landed.
#[test]
fn one_unknown_tag_removes_none_of_them() {
    let e = engine();
    let (task, by_ref) = tagged_task(&e);

    let err = e
        .tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api", "blockign"] }))
        .expect_err("a partly-unknown list may not partly apply");
    assert_eq!(err.code, ErrorCode::NotFound, "{}", err.message);

    assert_eq!(
        e.task_get(&by_ref).unwrap()["tags"],
        json!(["api", "release"]),
        "`api` was removable and must NOT have been removed"
    );
}

/// The empty-list refusal, mirroring `tag.add`'s. `tags: []` is a caller who
/// named no tag at all: removing nothing and answering ok would be the same
/// silent-success shape D52 exists to close, one level up.
#[test]
fn tag_remove_refuses_an_empty_tag_list() {
    let e = engine();
    let (task, _) = tagged_task(&e);

    let err = e
        .tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": [] }))
        .expect_err("an empty `tags` array names no tag");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(err.message.contains("tags"), "{}", err.message);
}

/// Reachability through the one seam every surface shares. The engine method
/// existing is not the same as the method being callable: `tag.remove` needs a
/// `PARAMS` row (or the D33 gate refuses `ref`/`tags` as unknown keys) *and* a
/// match arm (or it is `unknown method`), and each half fails differently.
#[test]
fn tag_remove_is_reachable_through_dispatch_and_published_by_capabilities() {
    let e = engine();
    let (task, _) = tagged_task(&e);

    let out = dispatch(
        &e,
        "tag.remove",
        &json!({ "ref": task["short_id"].clone(), "tags": ["api"] }),
    )
    .expect("tag.remove must be dispatchable, not just implemented");
    assert_eq!(out["tags"], json!(["release"]));

    let methods = tasqx_core::capabilities()["methods"].clone();
    assert!(
        methods.as_array().unwrap().contains(&json!("tag.remove")),
        "a method a client cannot feature-detect is a method it will not call: {methods}"
    );
}

// ---- dependency edges leave the same audit trail as every other edit --------

/// The `dependency.*` events recorded against one task, newest first (the
/// `task.add` noise every fixture generates is filtered out here so the counts
/// below read as "how many dependency edits were logged").
fn dependency_events(e: &Engine, short_id: &Value) -> Vec<Value> {
    let listed = e
        .event_list(&json!({ "ref": short_id.clone() }))
        .expect("event.list");
    listed["events"]
        .as_array()
        .expect("event.list returns an events array")
        .iter()
        .filter(|ev| {
            ev["op"]
                .as_str()
                .is_some_and(|op| op.starts_with("dependency."))
        })
        .cloned()
        .collect()
}

/// A task plus the blocker it will depend on, and the `{ref, depends_on}` params
/// naming that edge — the three values every test below starts from.
fn dependent_blocker_edge(e: &Engine) -> (Value, Value, Value) {
    let blocker = e.task_add(&json!({ "title": "blocker" })).expect("add");
    let dependent = e.task_add(&json!({ "title": "dependent" })).expect("add");
    let edge = json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    });
    (dependent, blocker, edge)
}

/// The events table is two things at once: the audit log, and the daemon's
/// change feed — the poller derives every `task.changed` push from new event
/// rows. So deleting `dependency_add`'s `insert_event` call breaks watchers
/// without breaking storage, and the whole workspace stayed green when it was
/// deleted: the edge still lands in `dependencies`, but nothing is announced,
/// so an open TUI or `tasqx watch` keeps reporting `blocked: false` and `why`
/// over a daemon answers from stale state. Nothing crashes, nothing turns red.
///
/// The payload names the blocker by UUID rather than by short_id (the short id
/// is a display handle a later import can re-mint), so the log stays meaningful
/// replayed against another store.
#[test]
fn dependency_add_logs_one_event_naming_the_blocker_by_uuid() {
    let e = engine();
    let (dependent, blocker, edge) = dependent_blocker_edge(&e);

    e.dependency_add(&edge).expect("dependency.add");

    let logged = dependency_events(&e, &dependent["short_id"]);
    assert_eq!(
        logged.len(),
        1,
        "one edge added => one logged edit, got {logged:#?}"
    );
    assert_eq!(logged[0]["op"], "dependency.add");
    assert_eq!(logged[0]["entity"], "task");
    // Recorded against the DEPENDENT: it is the task whose `blocked` flipped,
    // and the task a subscriber is watching.
    assert_eq!(logged[0]["entity_id"], dependent["id"]);
    assert_eq!(
        logged[0]["payload"]["depends_on"], blocker["id"],
        "the payload must carry the blocker's uuid, not its short_id"
    );

    // The blocker itself was not edited, so its own log stays empty.
    assert!(
        dependency_events(&e, &blocker["short_id"]).is_empty(),
        "the edge belongs to the dependent's history only"
    );
}

/// The removal half, and the case the `if removed > 0` guard exists for: taking
/// away an edge that was never there must append nothing and bump nothing.
/// Without the guard a no-op call would push a spurious `task.changed` to every
/// subscriber and invalidate a concurrent client's `expected_rev` for an edit
/// that did not happen — the optimistic-concurrency token has to mean "the task
/// really changed".
#[test]
fn dependency_remove_logs_one_event_and_a_no_op_removal_logs_none() {
    let e = engine();
    let (dependent, blocker, edge) = dependent_blocker_edge(&e);
    let dependent_ref = json!({ "ref": dependent["short_id"].clone() });

    e.dependency_add(&edge).expect("dependency.add");
    e.dependency_remove(&edge).expect("dependency.remove");

    let logged = dependency_events(&e, &dependent["short_id"]);
    assert_eq!(
        logged.len(),
        2,
        "add then remove => two logged edits, got {logged:#?}"
    );
    // event.list is newest-first (UUIDv7 ordering).
    assert_eq!(logged[0]["op"], "dependency.remove");
    assert_eq!(logged[0]["entity_id"], dependent["id"]);
    assert_eq!(
        logged[0]["payload"]["depends_on"], blocker["id"],
        "the removal must name the same uuid the addition did"
    );

    let rev_before = e.task_get(&dependent_ref).unwrap()["_rev"].clone();
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    // Removing the already-removed edge is not an error — and not an edit.
    e.dependency_remove(&edge)
        .expect("removing an absent edge is a no-op, not a failure");

    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a no-op removal appended an event the daemon would push as a change"
    );
    assert_eq!(
        e.task_get(&dependent_ref).unwrap()["_rev"],
        rev_before,
        "a no-op removal bumped `rev`, invalidating a client's expected_rev"
    );
}

/// The asymmetry between the two handlers, pinned deliberately rather than left
/// to be discovered: `dependency_add` inserts the edge with `INSERT OR IGNORE`,
/// so re-adding an existing dependency touches no row — yet it bumps `rev` and
/// appends a second `dependency.add` unconditionally, while `dependency_remove`
/// guards exactly that case (the test above).
///
/// Pinned as current behaviour because it is defensible on the log side — the
/// events table is append-only history and "the caller asked again" is a fact
/// that happened — but the `rev` bump is visible to clients, so if this is ever
/// made symmetric with removal, this test is the single place that has to
/// change, and it states what the old contract was.
#[test]
fn a_repeated_dependency_add_logs_a_second_event_and_bumps_rev() {
    let e = engine();
    let (dependent, _blocker, edge) = dependent_blocker_edge(&e);
    let dependent_ref = json!({ "ref": dependent["short_id"].clone() });

    e.dependency_add(&edge).expect("dependency.add");
    let rev_after_first = e.task_get(&dependent_ref).unwrap()["_rev"]
        .as_i64()
        .expect("_rev is an integer");

    let again = e
        .dependency_add(&edge)
        .expect("a duplicate add is accepted");

    // The graph did not change: one edge, still exactly one blocker.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM dependencies"), 1);
    assert_eq!(again["depends_on"].as_array().unwrap().len(), 1);
    assert_eq!(again["blocked"], true);

    // The history and the rev did move, though.
    let logged = dependency_events(&e, &dependent["short_id"]);
    assert_eq!(logged.len(), 2, "got {logged:#?}");
    assert!(logged.iter().all(|ev| ev["op"] == "dependency.add"));
    assert_eq!(
        e.task_get(&dependent_ref).unwrap()["_rev"],
        json!(rev_after_first + 1)
    );
}

/// `is_blocked` gates on BOTH sides — `self.status NOT IN (terminal)` as well
/// as the blocker's — but `unmet_blockers` used to gate on the blocker alone,
/// so the two fields on `task.get` could disagree: a dependent marked `done`
/// while its blocker was still open answered `blocked: false` sitting right
/// next to a non-empty `unmet_blockers` naming that same open blocker (task
/// #69). A closed task cannot be "blocked" by definition — there is nothing
/// left for it to wait on — so a done dependent must report neither flag.
#[test]
fn a_done_dependent_answers_no_unmet_blockers_even_while_its_blocker_is_open() {
    let e = engine();
    let (dependent, _blocker, edge) = dependent_blocker_edge(&e);
    e.dependency_add(&edge).expect("dependency.add");

    // The blocker is left pending; only the dependent is completed — with
    // `force`, because D150 is what refuses that completion now, and the fact
    // under test is what the store says about the dependent once it is closed.
    e.task_done(&json!({ "ref": dependent["short_id"].clone(), "force": true }))
        .expect("task.done");

    let got = e
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .expect("task.get");
    assert_eq!(got["blocked"], false, "got {got:#?}");
    assert_eq!(got["unmet_blockers"], json!([]), "got {got:#?}");
}

/// `unmet_blockers` names exactly the open blockers, by short_id and title,
/// and nothing else — a resolved blocker (`done`) must not leak into the
/// array even when another blocker on the same task is still open.
#[test]
fn unmet_blockers_names_exactly_the_open_blockers_with_short_id_and_title() {
    let e = engine();
    let dependent = e.task_add(&json!({ "title": "dependent" })).expect("add");
    let open_blocker = e
        .task_add(&json!({ "title": "open blocker" }))
        .expect("add");
    let done_blocker = e
        .task_add(&json!({ "title": "done blocker" }))
        .expect("add");

    e.dependency_add(&json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": open_blocker["short_id"].clone(),
    }))
    .expect("dependency.add");
    e.dependency_add(&json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": done_blocker["short_id"].clone(),
    }))
    .expect("dependency.add");

    e.task_done(&json!({ "ref": done_blocker["short_id"].clone() }))
        .expect("task.done");

    let got = e
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .expect("task.get");
    assert_eq!(got["blocked"], true, "got {got:#?}");
    assert_eq!(
        got["unmet_blockers"],
        json!([{
            "short_id": open_blocker["short_id"].clone(),
            "title": "open blocker",
        }]),
        "got {got:#?}"
    );
}

/// A dependency added onto a task that was ALREADY done before the edge
/// existed must never show up as blocking it — `dependency.add` cannot
/// resurrect a `blocked` state on a task that finished before the edge did.
///
/// Covers both answers to that question: the one `dependency.add` computes for
/// itself inside its write transaction (`relationships/dependencies.rs`, which asks
/// `is_blocked` before the commit) and the one `task.get` reads afterwards off
/// `unmet_blockers`. They are two readers of one predicate (D145) and a fix
/// that reached only the read path would leave the write path's response
/// telling the caller the closed task had just become blocked.
#[test]
fn a_dependency_added_onto_an_already_done_task_never_shows_as_unmet() {
    let e = engine();
    let (dependent, _blocker, edge) = dependent_blocker_edge(&e);

    e.task_done(&json!({ "ref": dependent["short_id"].clone() }))
        .expect("task.done");
    let added = e.dependency_add(&edge).expect("dependency.add");
    assert_eq!(
        added["blocked"], false,
        "the write path's own answer must agree with task.get, got {added:#?}"
    );

    let got = e
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .expect("task.get");
    assert_eq!(got["blocked"], false, "got {got:#?}");
    assert_eq!(got["unmet_blockers"], json!([]), "got {got:#?}");
}

/// Every surface that answers "is this blocked?" reads ONE predicate
/// (`unmet_blocker_source`, D145): `task.get`'s `blocked`/`unmet_blockers`
/// pair, the bulk set behind every `task.list` row, and the `blocked` that
/// `dependency.add` computes inside its own write transaction. They were three
/// hand-copied WHERE clauses, and the copy that forgot the dependent's own
/// status is the defect D145 records — a per-surface test cannot catch a rule
/// that drifts on one surface only, so this pins all three against the same
/// three shapes at once: #2 open behind an open blocker (blocked), #3 done
/// behind that same still-open blocker (a closed task is never blocked), and
/// #4 open behind a CANCELLED blocker (resolved means `done` *or* `cancelled`,
/// D11).
#[test]
fn every_blocked_reader_answers_from_the_same_predicate() {
    let e = engine();
    let add = |title: &str| e.task_add(&json!({ "title": title })).expect("add");
    let blocker = add("open blocker"); // #1, left pending throughout
    let open_dependent = add("open dependent"); // #2
    let done_dependent = add("done dependent"); // #3
    let dependent_of_cancelled = add("dependent of cancelled"); // #4
    let cancelled_blocker = add("cancelled blocker"); // #5

    let edge = |dependent: &Value, on: &Value| {
        json!({
            "ref": dependent["short_id"].clone(),
            "depends_on": on["short_id"].clone(),
        })
    };
    let edges = [
        edge(&open_dependent, &blocker),
        edge(&done_dependent, &blocker),
        edge(&dependent_of_cancelled, &cancelled_blocker),
    ];
    for e_json in &edges {
        e.dependency_add(e_json).expect("dependency.add");
    }
    // Closed AFTER the edge exists: the dependent's own status is what has to
    // clear the flag, not the absence of an edge.
    // `force`: D150 refuses a completion behind an open blocker, and this
    // fixture needs exactly that shape — #3 done while #1 is still pending.
    e.task_done(&json!({ "ref": done_dependent["short_id"].clone(), "force": true }))
        .expect("task.done");
    e.task_cancel(&json!({ "ref": cancelled_blocker["short_id"].clone() }))
        .expect("task.cancel");

    let listed = e
        .task_list(&json!({ "sort": ["short_id"] }))
        .expect("task.list");
    let row = |short_id: &Value| {
        listed["tasks"]
            .as_array()
            .expect("tasks array")
            .iter()
            .find(|t| t["short_id"] == *short_id)
            .unwrap_or_else(|| panic!("no task.list row for #{short_id}, got {listed:#?}"))
            .clone()
    };

    let expected = [
        (
            &open_dependent,
            true,
            json!([{ "short_id": blocker["short_id"].clone(), "title": "open blocker" }]),
        ),
        (&done_dependent, false, json!([])),
        (&dependent_of_cancelled, false, json!([])),
    ];
    for ((task, blocked, unmet), edge) in expected.iter().zip(edges.iter()) {
        let short_id = &task["short_id"];
        let got = e
            .task_get(&json!({ "ref": short_id.clone() }))
            .expect("task.get");
        assert_eq!(
            got["blocked"],
            json!(blocked),
            "task.get #{short_id} blocked, got {got:#?}"
        );
        assert_eq!(
            got["unmet_blockers"], *unmet,
            "task.get #{short_id} unmet_blockers, got {got:#?}"
        );
        assert_eq!(
            row(short_id)["blocked"],
            json!(blocked),
            "task.list #{short_id} blocked, got {listed:#?}"
        );
        // Re-adding an edge that is already there is accepted (see
        // `a_repeated_dependency_add_logs_a_second_event_and_bumps_rev`) and
        // re-answers `blocked` from inside the write transaction — the write
        // path's own reading of the predicate, taken before the commit.
        let again = e.dependency_add(edge).expect("dependency.add");
        assert_eq!(
            again["blocked"],
            json!(blocked),
            "dependency.add #{short_id} blocked, got {again:#?}"
        );
    }
}

/// The whole-surface floor for the class of regression the tests above cover
/// one handler at a time: a handler that opens a mutation transaction must also
/// append an event inside it, because DESIGN's coupling is commit => exactly one
/// event, and the daemon has no other way to learn that anything changed.
///
/// The mutating set is DERIVED from the source, not listed here. A hand-written
/// list's failure mode is the handler nobody remembers to add to it — which is
/// how `dependency.add` and `dependency.remove` came to have no event assertion
/// at all — so the scan asks the code which handlers mutate: every method whose
/// body reaches for `begin_mutation`. A new handler is therefore covered the
/// day it is written.
///
/// What a text scan cannot see is that the right op reaches the right row with
/// the right payload; that is what the per-handler tests are for. What it does
/// catch, for all twenty-four at once and at zero runtime cost, is the write
/// disappearing entirely — the mutation that stayed green.
#[test]
fn every_handler_that_opens_a_mutation_also_appends_an_event() {
    let sources = production_fns(engine_sources::read());
    for helper in EVENT_VIA_HELPER {
        // `fn NAME(` at any visibility: `insert_link` is `pub(super)` (D238).
        let name = helper.trim_end_matches('(');
        let body = sources
            .iter()
            .flat_map(|(_, fns)| fns)
            .find(|f| f.name == name)
            .and_then(|f| f.body.as_deref())
            .unwrap_or_else(|| {
                panic!(
                    "`{helper}` is named as a handler's event door, and the \
                 engine sources hold no such function"
                )
            });
        // A door appends the event itself, or hands it to another door that
        // does: `claim_within` writes through `write_claim`, itself checked.
        let delegates = EVENT_VIA_HELPER
            .iter()
            .filter(|h| **h != helper)
            .any(|h| body.contains(h));
        assert!(
            body.contains("insert_event(") || delegates,
            "`{helper}` is named as a handler's event door and appends no event itself"
        );
    }
    let (silent, mutating) = eventless_mutations(&sources);
    assert!(
        silent.is_empty(),
        "a handler opens a mutation transaction but appends no event — the write \
         would land while every watcher (daemon push, `tasqx watch`, the audit \
         log) is told nothing:\n{}",
        silent.join("\n")
    );
    assert!(
        mutating >= 26,
        "the scan found only {mutating} mutating handlers — it has stopped matching"
    );
}

/// One handler opens a mutation and deliberately appends no event, and it is
/// named here rather than skipped by a rule, so adding a second one is a
/// decision somebody has to write down. `otlp_ingest` grows the raw OTLP
/// staging buffer; those rows are attributed to a task only later, by session
/// id and time window, so at ingest there is no entity whose watchers could be
/// told anything. Every other mutation here changes a task.
const EVENTLESS_BY_DESIGN: [&str; 1] = ["otlp_ingest"];

/// Two handlers append their event one hop down, in the writer they share:
/// `memory_import` and `memory_refresh` both land a doc through `upsert_doc`
/// (#789), which is where the `memory.add` event is written. The helper is
/// NAMED rather than the rule loosened, and the guard checks that it really
/// does append an event — so delegation cannot become the hiding place this
/// guard exists to close.
/// D236: `task_claim` and `task_start` both write a lease through
/// `write_claim`, which appends the `claim`/`renew`/`takeover` event.
/// D241: `memory_add` lands its doc through `insert_new_doc`, the write
/// `note.promote` shares. D291: `task_claim` and `task_start`'s `claim`
/// share `claim_within`, which writes the lease through `write_claim`.
const EVENT_VIA_HELPER: [&str; 6] = [
    "upsert_doc(",
    "write_claim(",
    "claim_within(",
    "write_note(",
    "insert_link(",
    "insert_new_doc(",
];

/// The production roster, each source read through `support/rust_source.rs`:
/// test-module files dropped, comments and literals blanked, test-only items
/// skipped. A test module's same-named fn cannot stand in for a helper, and a
/// raw string or a comment that looks like a method cannot move a boundary or
/// hide a handler.
fn production_fns(roster: Vec<(String, String)>) -> Vec<(String, Vec<rust_source::FnItem>)> {
    engine_sources::production_of(roster)
        .into_iter()
        .map(|(file, text)| (file, rust_source::fn_items(&text)))
        .collect()
}

/// The handlers in `sources` that open a mutation and append no event, as
/// `file: name`, and how many mutating handlers there are.
fn eventless_mutations(sources: &[(String, Vec<rust_source::FnItem>)]) -> (Vec<String>, usize) {
    let mut mutating = 0;
    let mut silent = Vec::new();
    for (file, fns) in sources {
        // `pub(crate)` too: `otlp_ingest` is crate-private (#90) and still a
        // handler this scan has to see.
        let handlers = fns
            .iter()
            .filter(|f| f.vis == "pub" || f.vis == "pub(crate)");
        for f in handlers {
            let Some(body) = f.body.as_deref() else {
                continue;
            };
            if !body.contains("self.begin_mutation()") {
                continue;
            }
            let name = f.name.as_str();
            mutating += 1;
            if EVENTLESS_BY_DESIGN.contains(&name) {
                continue;
            }
            if !(body.contains("insert_event(")
                || EVENT_VIA_HELPER.iter().any(|h| body.contains(h)))
            {
                silent.push(format!("{file}: {name}"));
            }
        }
    }
    (silent, mutating)
}

/// Task #95: the shared mutation fixture turns the handler scan red on its
/// real offenders only: the `pub async fn` in the fixture itself and the
/// method in the `tests.rs` its `#[path]` compiles. The decoys in a comment, a
/// raw string, the nested test-only items and the `#[cfg(test)]` module file
/// add no handler.
#[test]
fn the_handler_scan_flags_only_the_real_offenders_in_the_shared_fixture() {
    let sources = production_fns(engine_sources::guard_fixture_roster());
    assert_eq!(
        eventless_mutations(&sources),
        (
            vec![
                "engine.rs: offender".to_string(),
                "engine.rs: test_event_only".to_string(),
                "engine/tests.rs: via_path".to_string()
            ],
            3
        )
    );
}

/// Task #95: the event-op scan reads the fixture's one production op and
/// none of the decoys' ops.
#[test]
fn the_event_op_scan_reads_only_the_real_op_in_the_shared_fixture() {
    let ops = event_ops_in(engine_sources::guard_fixture_roster());
    assert_eq!(ops, BTreeSet::from(["fixture.op".to_string()]));
}

/// The handler scan above finds method boundaries in code only: a raw string
/// whose line starts with four spaces and `pub` once split `otlp_ingest` off
/// from its body and hid it from the scan.
#[test]
fn a_raw_string_that_looks_like_a_method_does_not_hide_a_handler() {
    let text = r####"
impl Engine {
    pub fn doc(&self) -> &'static str {
        r#"
    pub fn fake() {
"#
    }
    pub(crate) fn otlp_ingest(&self) {
        let tx = self.begin_mutation();
    }
}
"####;
    let fns = rust_source::fn_items(text);
    let names: Vec<(&str, &str)> = fns
        .iter()
        .map(|f| (f.name.as_str(), f.vis.as_str()))
        .collect();
    assert_eq!(names, [("doc", "pub"), ("otlp_ingest", "pub(crate)")]);
    assert!(fns[1]
        .body
        .as_deref()
        .is_some_and(|b| b.contains("self.begin_mutation()")));
}

// ---- event.revert (undo) ----------------------------------------------------

/// Every `op` string literal the engine hands to `insert_event`, read out of the
/// engine sources rather than listed here (D30).
///
/// The extraction is deliberately strict: `insert_event(tx, Entity::X, id, "op",
/// payload)` has its op at argument index three, and anything that is not a
/// plain string literal there panics naming the file. A scanner that quietly
/// skipped a call site it could not parse would under-report the vocabulary,
/// which is the one failure mode that makes the guard below pass vacuously.
fn event_ops_the_engine_writes() -> BTreeSet<String> {
    event_ops_written_by(engine_sources::read())
}

/// [`event_ops_the_engine_writes`] over any engine roster.
fn event_ops_written_by(mut sources: Vec<(String, String)>) -> BTreeSet<String> {
    // The storage module too: the D172 tag migration logs `tag.normalize` from
    // there. It also holds `insert_event`'s own definition, skipped below.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources.extend(engine_sources::read_module(&src, "storage"));
    event_ops_in(sources)
}

/// The ops `roster`'s production code passes to `insert_event`.
fn event_ops_in(sources: Vec<(String, String)>) -> BTreeSet<String> {
    const CALL: &str = "insert_event(";
    let mut ops = BTreeSet::new();
    // A standalone test module carries no attribute of its own, so the
    // production roster drops those files; the shared lexer then blanks the
    // test-only items, the comments (the prose above a call site quotes the
    // helper's name constantly) and every literal but a one-line string, the op.
    for (file, source) in engine_sources::production_of(sources) {
        let code = rust_source::production_code(&source);
        for (i, _) in code.match_indices(CALL) {
            if code[..i].ends_with("fn ") {
                continue;
            }
            let args = &code[i + CALL.len()..];
            let op = args.split(',').nth(3).unwrap_or("").trim();
            let literal = op
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or_else(|| {
                    panic!(
                        "{file}: an insert_event call passes {op:?} as its op, which this scan \
                         cannot read as a string literal — the undo vocabulary guard would \
                         silently stop covering it"
                    )
                });
            ops.insert(literal.to_string());
        }
    }
    ops
}

/// A standalone test module that seeds a fixture with `insert_event` writes no
/// production operation, so its op must stay out of the undo vocabulary.
#[test]
fn a_test_module_insert_event_is_not_an_op_the_engine_writes() {
    let root = engine_sources::fixture(
        "event-ops",
        &[
            ("engine.rs", "#[cfg(test)]\nmod seed;\n"),
            (
                "engine/seed.rs",
                "fn seed() { insert_event(tx, Entity::Task, id, \"fixture.seed\", p); }\n",
            ),
        ],
    );
    let ops = event_ops_written_by(engine_sources::read_from(&root));
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        !ops.contains("fixture.seed"),
        "a test module's insert_event was read as an engine op: {ops:?}"
    );
}

/// Rule 2, enforced structurally: every operation the engine can write is either
/// undoable or refused BY NAME with a reason, and neither table names an op
/// nothing writes.
///
/// Without this, a mutation added tomorrow falls through to `undo`'s generic
/// "this build has never seen that op" message — which is the right answer for a
/// store written by a NEWER tasqx and the wrong one for an op this very binary
/// writes, because it tells the operator nothing about what would take it back.
/// The reverse direction matters just as much: an entry left behind after its
/// writer is deleted is a refusal message describing an operation that can no
/// longer happen.
#[test]
fn every_event_op_the_engine_writes_is_either_undoable_or_refused_by_name() {
    let written = event_ops_the_engine_writes();

    for op in &written {
        let undoable = UNDOABLE_OPS.contains(&op.as_str());
        let refused = NOT_UNDOABLE.iter().any(|(known, _)| known == op);
        assert!(
            undoable ^ refused,
            "`{op}` is written by the engine but is {} — it must be in exactly one of \
             UNDOABLE_OPS (with an exact inverse) or NOT_UNDOABLE (with the reason and what \
             does take it back)",
            match (undoable, refused) {
                (false, false) => "in neither undo table",
                _ => "in both undo tables",
            }
        );
    }

    for op in UNDOABLE_OPS {
        assert!(
            written.contains(op),
            "UNDOABLE_OPS names `{op}`, which no engine handler writes any more — undo claims to \
             reverse an operation that cannot happen"
        );
    }
    for (op, why) in NOT_UNDOABLE {
        assert!(
            written.contains(*op),
            "NOT_UNDOABLE names `{op}`, which no engine handler writes any more — a refusal \
             message for an operation that cannot happen"
        );
        assert!(
            why.len() > 60,
            "`{op}`'s refusal is {} characters, which cannot both name the reason and say what \
             does take it back",
            why.len()
        );
    }

    // A source-scanning guard's real failure mode is matching nothing. Twenty-two
    // distinct ops exist at the time of writing; re-derive from the count this
    // guard reports rather than adding the number of ops you just wrote.
    assert!(
        written.len() >= 22,
        "the scan found only {} event ops — it has stopped matching: {written:?}",
        written.len()
    );
}

/// A task carrying two tags, a note, a blocker it depends on, and a closed
/// interval — one fixture per undoable op, so each test below can put the store
/// into the shape it needs with one more call.
fn undo_fixture(e: &Engine) -> (Value, Value) {
    let blocker = e.task_add(&json!({ "title": "blocker" })).expect("add");
    let task = e.task_add(&json!({ "title": "Ship v1" })).expect("add");
    e.tag_add(&json!({ "ref": task["short_id"].clone(), "tags": ["api", "release"] }))
        .expect("tag.add");
    (task, blocker)
}

/// The whole shape of an undo, on the op whose inverse is exact by construction
/// (D52's all-or-nothing pre-check): the tag comes back, the answer NAMES what
/// it undid, and — rule 1 — the original event is still in the log with a fresh
/// `undo` event behind it rather than in place of it.
#[test]
fn undo_puts_a_removed_tag_back_and_says_what_it_undid() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");
    let rev_before = e.task_get(&by_ref).unwrap()["_rev"].as_i64().unwrap();
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let out = e.event_revert_with(&json!({})).expect("undo");

    assert_eq!(
        e.task_get(&by_ref).unwrap()["tags"],
        json!(["api", "release"]),
        "the tag must be back in the store, not only in the answer"
    );
    // Rule 4: it says what it undid, naming the task and the operation.
    assert_eq!(out["reverted"]["op"], "tag.remove");
    assert_eq!(out["short_id"], task["short_id"]);
    assert_eq!(
        out["title"], "Ship v1",
        "a short_id alone is not something anyone recognizes at a glance"
    );
    assert_eq!(out["restored"]["tags"], json!(["api"]));
    assert_eq!(
        e.task_get(&by_ref).unwrap()["_rev"],
        json!(rev_before + 1),
        "undo really changed the task, so a client's expected_rev must move with it"
    );

    // Rule 1: APPEND, never rewrite. The `tag.remove` row is untouched and a new
    // `undo` row sits behind it naming the event it reversed.
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before + 1,
        "undo must add one event, not remove the one it reversed"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events WHERE op='tag.remove'"),
        1,
        "the reversed event was deleted — every consumer of the log (D3 sync, \
         `event.list`, the daemon feed) has just been lied to about what happened"
    );
    let logged = e
        .event_list(&json!({ "ref": task["short_id"].clone(), "limit": 1 }))
        .unwrap();
    assert_eq!(logged["events"][0]["op"], "undo");
    assert_eq!(
        logged["events"][0]["payload"]["reverted"], out["reverted"]["event"],
        "the compensating event must name the event it reversed, or the log cannot \
         be read as `X happened, then it was undone`"
    );
    assert_eq!(logged["events"][0]["payload"]["reverted_op"], "tag.remove");
}

/// A pending task with a closed, backdated interval, and the `stop` answer.
fn undo_stopped_fixture(e: &Engine) -> Value {
    let (task, _) = undo_fixture(e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.task_start(&by_ref).expect("start");
    e.conn()
        .execute(
            "UPDATE tasks SET active_since = '2020-01-01T00:00:00Z' WHERE short_id = ?1",
            params![task["short_id"].as_i64().unwrap()],
        )
        .expect("backdate the interval so it has measurable length");
    e.task_stop(&by_ref).expect("stop")
}

/// stop: the interval reopens, the seconds it folded in come back off, and the
/// interval starts where it did before — `event_ts - tracked`.
#[test]
fn undo_reopens_the_interval_a_stop_closed() {
    let e = engine();
    let stopped = undo_stopped_fixture(&e);
    assert!(
        count(
            &e,
            "SELECT tracked_seconds FROM tasks WHERE title = 'Ship v1'"
        ) > 0,
        "precondition: the stop tracked time"
    );

    let out = e.event_revert_with(&json!({})).expect("undo the stop");
    assert_eq!(out["reverted"]["op"], "stop");
    assert_eq!(out["restored"]["tracked"], stopped["tracked"]);
    // The interval was backdated to this instant, so event_ts - tracked must land
    // exactly on it; a sign flip lands years away.
    assert_eq!(out["restored"]["interval_started"], "2020-01-01T00:00:00Z");
    assert_eq!(
        e.task_get(&json!({ "ref": out["short_id"].clone() }))
            .unwrap()["status"],
        "active",
        "the interval must be open again"
    );
    // Read straight out of the column rather than off the rendered `tracked`
    // string: an ISO duration would round the claim.
    assert_eq!(
        count(
            &e,
            "SELECT tracked_seconds FROM tasks WHERE title = 'Ship v1'"
        ),
        0,
        "the seconds `stop` folded into the total must come back off, exactly — \
         that is the number every report reads"
    );
}

/// `undo` of a stop only makes sense on the pending task stop left behind.
#[test]
fn undo_of_a_stop_refuses_when_the_task_is_no_longer_pending() {
    let e = engine();
    undo_stopped_fixture(&e);
    e.conn()
        .execute(
            "UPDATE tasks SET status = 'active' WHERE title = 'Ship v1'",
            [],
        )
        .expect("reopen outside the log");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must refuse a non-pending task");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("is active"),
        "the refusal must name the status it found: {}",
        err.message
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
}

/// Taking the interval back must not leave a negative total.
#[test]
fn undo_of_a_stop_refuses_when_it_would_leave_a_negative_total() {
    let e = engine();
    undo_stopped_fixture(&e);
    e.conn()
        .execute(
            "UPDATE tasks SET tracked_seconds = 0 WHERE title = 'Ship v1'",
            [],
        )
        .expect("edit the total outside the log");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must refuse a negative total");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("negative total"),
        "the refusal must say why: {}",
        err.message
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
}

/// dependency.remove: the edge goes back, named by the blocker's short_id.
#[test]
fn undo_puts_a_removed_dependency_edge_back() {
    let e = engine();
    let (task, blocker) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    let edge = json!({
        "ref": task["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    });
    e.dependency_add(&edge).expect("dependency.add");
    e.dependency_remove(&edge).expect("dependency.remove");
    assert_eq!(e.task_get(&by_ref).unwrap()["depends_on"], json!([]));

    let out = e
        .event_revert_with(&json!({}))
        .expect("undo the dependency removal");
    assert_eq!(out["reverted"]["op"], "dependency.remove");
    assert_eq!(out["restored"]["depends_on"], blocker["short_id"]);
    let got = e.task_get(&by_ref).unwrap();
    assert_eq!(got["depends_on"], json!([blocker["short_id"].clone()]));
    assert_eq!(got["blocked"], true, "the edge is load-bearing again");
}

/// An edge put back by something other than the log must be refused, not
/// reported as restored.
#[test]
fn undo_of_a_dependency_removal_refuses_when_the_edge_is_back_already() {
    let e = engine();
    let (task, blocker) = undo_fixture(&e);
    let edge = json!({
        "ref": task["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    });
    e.dependency_add(&edge).expect("dependency.add");
    e.dependency_remove(&edge).expect("dependency.remove");
    e.conn()
        .execute(
            "INSERT INTO dependencies (task_id, depends_on_id) \
             SELECT t.id, b.id FROM tasks t, tasks b WHERE t.title = 'Ship v1' AND b.title = 'blocker'",
            [],
        )
        .expect("re-attach the edge outside the log");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must refuse an edge already present");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("already depends on"),
        "the refusal must say the edge is back already: {}",
        err.message
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
}

/// annotation.add: the note is gone, and the answer shows the text that went.
#[test]
fn undo_removes_an_added_annotation_and_shows_its_text() {
    let e = engine();
    let (task, _blocker) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.annotation_add(&json!({ "ref": task["short_id"].clone(), "body": "wrong task" }))
        .expect("annotation.add");

    let out = e.event_revert_with(&json!({})).expect("undo the note");
    assert_eq!(out["reverted"]["op"], "annotation.add");
    assert_eq!(
        out["restored"]["annotation"], "wrong task",
        "the answer must show the text it removed — it is the only copy left"
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["annotations"],
        json!([]),
        "the note must be gone from the store"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM annotations_fts"),
        0,
        "the FTS row must go with it, or `memory search` keeps finding a note that is not there"
    );
}

/// A note already gone must be refused: answering with an empty body would claim
/// a removal undo did not make.
#[test]
fn undo_of_an_annotation_add_refuses_when_the_note_is_already_gone() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    e.annotation_add(&json!({ "ref": task["short_id"].clone(), "body": "wrong task" }))
        .expect("annotation.add");
    e.conn()
        .execute("DELETE FROM annotations", [])
        .expect("delete the note outside the log");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must refuse a missing note");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("already gone"),
        "the refusal must say the note is gone: {}",
        err.message
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
}

/// An op this build has never heard of (a store written by a newer tasqx, D12)
/// must refuse by name and say it is unknown, not be given a guessed inverse.
/// No in-repo call writes such an op, so the event is seeded directly.
#[test]
fn undo_refuses_an_op_this_build_has_never_heard_of() {
    let e = engine();
    undo_fixture(&e);
    e.conn()
        .execute(
            "INSERT INTO events (id, entity, entity_id, op, payload, ts, actor) \
             SELECT 'zzz-future', 'task', id, 'task.teleport', '{}', '2030-01-01T00:00:00Z', 'user' \
             FROM tasks WHERE title = 'Ship v1'",
            [],
        )
        .expect("seed an event from a newer tasqx");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("an unknown op must refuse, not guess an inverse");

    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("`task.teleport`"),
        "the refusal must name the op it will not reverse: {}",
        err.message
    );
    assert!(
        err.message.contains("never seen"),
        "the refusal must say the op is unknown to this build: {}",
        err.message
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a refused undo wrote an event"
    );
}

/// #422: the newest event is the row written last, not the row whose id sorts
/// highest — and on any store that has ever seen a `store.import` those are two
/// different rows.
///
/// An import replays an event under the id the document gave it (#176: that
/// verbatim id is exactly what makes re-importing a shared history a no-op
/// instead of a duplicate), so the log can hold ids no clock on this machine
/// ever minted. `z` is above every hex digit a UUIDv7 can carry, so an
/// id-ordered "newest" puts this foreign `done` above every write the user
/// makes afterwards, for the life of the store — not for a window.
///
/// The shape of the damage is both halves of `undo`: here the foreign row is
/// refused, so the user's annotation cannot be taken back and the refusal names
/// a completion nobody typed; had the foreign row carried one of the four
/// undoable ops instead, `undo` would have reversed *it* and reported success
/// over a task the user was not looking at.
#[test]
fn undo_reverses_the_last_write_not_an_imported_event_whose_id_sorts_above_it() {
    let e = engine();
    let task = e.task_add(&json!({ "title": "Ship v1" })).expect("add");
    let by_ref = json!({ "ref": task["short_id"].clone() });

    e.store_import(&json!({
        "tasks": [],
        "events": [{
            "id": "zzzzzzzz-zzzz-zzzz-zzzz-zzzzzzzzzzzz",
            "entity": "task",
            "entity_id": task["id"].clone(),
            "op": "done",
            "payload": {},
            "ts": "2020-01-01T00:00:00Z",
        }],
    }))
    .expect("replaying an event under its own id is what an import IS");

    // The user's own last write, made after the import — the change `undo`
    // exists to take back.
    e.annotation_add(&json!({ "ref": task["short_id"].clone(), "body": "call the printer" }))
        .expect("annotation.add");

    let out = e
        .event_revert_with(&json!({}))
        .expect("undo must reach the write made last, not a row imported before it");
    assert_eq!(
        out["reverted"]["op"], "annotation.add",
        "the newest event is the one appended last, whatever its id happens to sort like"
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["annotations"],
        json!([]),
        "and it really removed the note, rather than reporting a restoration it never made"
    );
}

// ---- annotation.remove (D113) -----------------------------------------------

/// The secret-scrub scenario D113 exists for, end to end: add a note, remove
/// it, and check the text is actually gone from the sqlite file — not merely
/// filtered out of `task.get`. A flag beside an untouched `body` column would
/// pass every read-surface assertion here and still leave the secret sitting
/// in the `.db` file, which is exactly the gap this test is written to catch.
#[test]
fn annotation_remove_scrubs_the_body_from_storage_not_merely_from_the_read_surface() {
    let e = engine();
    let task = e
        .task_add(&json!({ "title": "rotate the leaked key" }))
        .expect("add");
    let sid = task["short_id"].clone();
    let added = e
        .annotation_add(&json!({ "ref": sid.clone(), "body": "sk-super-secret-token" }))
        .expect("annotation.add");
    let id = added["annotation"]["id"].as_str().unwrap().to_string();

    let out = e
        .annotation_remove(&json!({ "ref": sid.clone(), "annotation_id": id }))
        .expect("annotation.remove");
    assert_eq!(out["short_id"], sid);
    assert_eq!(out["removed"]["id"], id);
    assert!(
        out["removed"].get("body").is_none(),
        "the response must not echo the scrubbed text back — that would recreate the leak in \
         the API response: {out}"
    );

    // Gone from the read surface.
    let got = e.task_get(&json!({ "ref": sid.clone() })).unwrap();
    assert_eq!(
        got["annotations"],
        json!([]),
        "a removed annotation must not appear in task.get's list"
    );
    assert_eq!(
        got["annotations_total"], 0,
        "the total must also exclude a removed annotation"
    );

    // Gone from storage, not merely hidden: the row stays (the tombstone), but
    // its body is overwritten. This is the assertion a soft-delete-with-a-flag
    // implementation would fail.
    let body: String = e
        .conn()
        .query_row(
            "SELECT body FROM annotations WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .expect("the tombstone row stays in the table");
    assert_eq!(
        body, "",
        "the secret must be physically gone from the store, not just filtered out of reads"
    );

    // The tombstone: the row, its `removed` timestamp, stay for audit.
    let removed_ts: Option<String> = e
        .conn()
        .query_row(
            "SELECT removed FROM annotations WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .expect("row still present");
    assert!(
        removed_ts.is_some(),
        "a tombstone (the removal timestamp) must remain even though the text is gone"
    );

    // Gone from the FTS index too, or a search would keep finding text that no
    // longer exists anywhere in the store.
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM annotations_fts WHERE annotations_fts MATCH 'secret'"
        ),
        0,
        "the scrubbed body must not still be findable through memory.search's index"
    );

    // The removal event itself never carries the body — recording it there
    // would just move the leak from one table to another.
    let payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'annotation.remove' ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .expect("the removal wrote an event");
    assert!(
        !payload.contains("sk-super-secret-token"),
        "the annotation.remove event payload must not carry the removed text: {payload}"
    );
}

/// The reviewer-found hole in the version of D113 that shipped first: the
/// `annotations` row and its FTS index were scrubbed, but the ORIGINAL
/// `annotation.add` event — append-only, and readable forever via `event.list`
/// and `store.export`, an UNEXPOSED-nothing, fully public method — still
/// carried the full plaintext body. `event.list` and `store.export` are
/// exactly the two surfaces D113(2) itself named as what a hard delete has to
/// defeat ("gone from the file, not just hidden"), so this test reproduces the
/// leak the reviewer found and pins it closed: annotate with a marker string,
/// remove it, and assert the marker is absent from BOTH surfaces' full output,
/// not merely from the fields a narrower assertion might happen to check.
#[test]
fn annotation_remove_redacts_the_original_add_event_so_event_list_and_export_stop_leaking_it() {
    let e = engine();
    let task = e
        .task_add(&json!({ "title": "rotate the leaked key" }))
        .expect("add");
    let sid = task["short_id"].clone();
    const MARKER: &str = "sk-reviewer-found-this-secret-marker";
    let added = e
        .annotation_add(&json!({ "ref": sid.clone(), "body": MARKER }))
        .expect("annotation.add");
    let id = added["annotation"]["id"].as_str().unwrap().to_string();

    // Before removal: the marker IS present in event.list, same as any other
    // event payload — this is the baseline the leak-closure below has to move.
    let before = e
        .event_list(&json!({ "ref": sid.clone() }))
        .expect("event.list");
    assert!(
        before.to_string().contains(MARKER),
        "sanity check: the marker must be visible before removal, or this test proves nothing"
    );

    e.annotation_remove(&json!({ "ref": sid.clone(), "annotation_id": id.clone() }))
        .expect("annotation.remove");

    let after_events = e
        .event_list(&json!({ "ref": sid.clone() }))
        .expect("event.list");
    assert!(
        !after_events.to_string().contains(MARKER),
        "event.list must not leak the removed body through the original annotation.add event: \
         {after_events}"
    );

    let export = e.store_export(&json!({})).expect("store.export");
    assert!(
        !export.to_string().contains(MARKER),
        "store.export must not leak the removed body through the original annotation.add event: \
         {export}"
    );

    // The `annotation.add` event still exists and still names the annotation
    // id — only its body is redacted, the event itself is not deleted
    // (append-only holds).
    let add_payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'annotation.add' AND payload LIKE ?1",
            params![format!("%{id}%")],
            |r| r.get(0),
        )
        .expect("the original add event still exists, redacted");
    assert!(
        add_payload.contains(&id),
        "the redacted add event must still name the annotation id: {add_payload}"
    );
    assert!(
        !add_payload.contains(MARKER),
        "the redacted add event must not carry the body: {add_payload}"
    );
}

/// A LIVE annotation — never removed — must undo exactly as before: this
/// change only touches the event payload inside `annotation_remove`'s own
/// transaction, so a mistaken `annotation.add` with nothing else having
/// happened since must still be fully restorable by `undo`.
#[test]
fn undo_still_restores_a_live_annotation_unaffected_by_the_remove_redaction() {
    let e = engine();
    let task = e.task_add(&json!({ "title": "t" })).expect("add");
    let sid = task["short_id"].clone();
    let added = e
        .annotation_add(&json!({ "ref": sid.clone(), "body": "typed this by mistake" }))
        .expect("annotation.add");
    let id = added["annotation"]["id"].as_str().unwrap().to_string();

    let out = e
        .event_revert_with(&json!({}))
        .expect("a live annotation.add must still be undoable");
    assert_eq!(out["reverted"]["op"], "annotation.add");
    assert_eq!(out["restored"]["annotation"], "typed this by mistake");

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(
        got["annotations"],
        json!([]),
        "undo must still remove the mistaken annotation entirely"
    );

    // The row is gone outright (undo's own inverse, DELETE FROM annotations),
    // not merely tombstoned — confirm no redaction machinery from
    // annotation.remove ran on this path.
    let row_count: i64 = e
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM annotations WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        row_count, 0,
        "undo deletes the row; it does not tombstone it"
    );
}

/// Confirms there is no path from a redacted `annotation.add` event to a
/// corrupted or silently-empty restore: the moment `annotation.remove` writes
/// its event, THAT event is the newest one in the log, so `event_revert`
/// refuses by name before it ever reads the (redacted) `annotation.add`
/// payload — a null/empty body there is never mistaken for "restore an empty
/// annotation" because undo never reaches it.
#[test]
fn undo_never_reaches_a_redacted_add_event_through_the_now_newer_remove_event() {
    let e = engine();
    let task = e.task_add(&json!({ "title": "t" })).expect("add");
    let sid = task["short_id"].clone();
    let added = e
        .annotation_add(&json!({ "ref": sid.clone(), "body": "will be redacted" }))
        .expect("annotation.add");
    let id = added["annotation"]["id"].as_str().unwrap().to_string();
    e.annotation_remove(&json!({ "ref": sid.clone(), "annotation_id": id }))
        .expect("annotation.remove");

    // The newest event is annotation.remove, not the (now redacted)
    // annotation.add — undo's "exactly one step, the newest row" rule means
    // the redacted payload is never a candidate.
    // Ordered the way `undo` orders — by append order, not by id (#422).
    let newest_op: String = e
        .conn()
        .query_row(
            "SELECT op FROM events ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(newest_op, "annotation.remove");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("must refuse, not attempt a corrupted restore");
    assert!(
        err.message.contains("annotation.remove"),
        "the refusal names annotation.remove, never annotation.add: {}",
        err.message
    );

    // Confirm no row was touched: still tombstoned, still empty, no
    // resurrection with a null/empty body.
    let body: String = e
        .conn()
        .query_row(
            "SELECT body FROM annotations WHERE id = (SELECT id FROM annotations LIMIT 1)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        body, "",
        "the tombstone must stay exactly as annotation.remove left it"
    );
}

/// D113's ruling on question 3: `annotation.remove` is not undoable, because by
/// the time the event exists the body is already gone — there is nothing left
/// to restore. Pinned against the closed-set guard AND behaviourally: the
/// newest event being `annotation.remove` must refuse `undo` by name.
#[test]
fn undo_refuses_annotation_remove_because_the_body_is_already_gone() {
    let e = engine();
    let task = e.task_add(&json!({ "title": "t" })).expect("add");
    let sid = task["short_id"].clone();
    let added = e
        .annotation_add(&json!({ "ref": sid.clone(), "body": "gone by the time undo sees it" }))
        .expect("annotation.add");
    let id = added["annotation"]["id"].as_str().unwrap().to_string();
    e.annotation_remove(&json!({ "ref": sid.clone(), "annotation_id": id }))
        .expect("annotation.remove");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("annotation.remove must not be undoable");
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(
        err.message.contains("annotation.remove"),
        "the refusal must name the operation it will not reverse: {}",
        err.message
    );

    // Nothing changed: the annotation is still gone.
    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(got["annotations"], json!([]));
}

/// An id that never existed, and an id that has already been removed, are both
/// `not_found` — there is nothing to remove either way, and neither should
/// answer ok for work it did not do.
#[test]
fn annotation_remove_of_an_unknown_or_already_removed_id_is_not_found() {
    let e = engine();
    let task = e.task_add(&json!({ "title": "t" })).expect("add");
    let sid = task["short_id"].clone();

    let err = e
        .annotation_remove(&json!({ "ref": sid.clone(), "annotation_id": "not-a-real-id" }))
        .expect_err("an unknown annotation id must be refused");
    assert_eq!(err.code, ErrorCode::NotFound);

    let added = e
        .annotation_add(&json!({ "ref": sid.clone(), "body": "once" }))
        .expect("annotation.add");
    let id = added["annotation"]["id"].as_str().unwrap().to_string();
    e.annotation_remove(&json!({ "ref": sid.clone(), "annotation_id": id.clone() }))
        .expect("first removal succeeds");

    let err = e
        .annotation_remove(&json!({ "ref": sid, "annotation_id": id }))
        .expect_err("removing an already-removed annotation must also be refused");
    assert_eq!(
        err.code,
        ErrorCode::NotFound,
        "there is nothing left to remove either way, so it reads the same as an unknown id"
    );
}

/// #624: a mistyped annotation id on a HARD delete must list what is there,
/// so the retry names the right row instead of guessing. Live notes only — a
/// removed note has no text to quote and nothing left to remove.
#[test]
fn annotation_remove_of_an_unknown_id_lists_the_tasks_live_annotations() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).expect("add")["short_id"].clone();
    let keep = e
        .annotation_add(&json!({ "ref": sid.clone(), "body": "the ruling on the cache key" }))
        .expect("annotate")["annotation"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let gone = e
        .annotation_add(&json!({ "ref": sid.clone(), "body": "sk-secret" }))
        .expect("annotate")["annotation"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    e.annotation_remove(&json!({ "ref": sid.clone(), "annotation_id": gone.clone() }))
        .expect("remove");

    let err = e
        .annotation_remove(&json!({ "ref": sid, "annotation_id": "not-a-real-id" }))
        .expect_err("unknown id");
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(
        err.message.contains(&keep) && err.message.contains("the ruling on"),
        "the refusal must list the live annotation's id and first words: {}",
        err.message
    );
    assert!(
        !err.message.contains(&gone),
        "a removed annotation is not a candidate: {}",
        err.message
    );
}

/// Rule 2's refusal path, and the reason it names the op rather than saying
/// "cannot undo that": every one of these has a different way back, and a
/// refusal that does not say which one leaves the user guessing at a store they
/// have just changed by accident.
///
/// The three chosen are the three whole classes of refusal: an operation whose
/// event records the NEW values only (`modify`), one whose effect is compound
/// (`done` — recurrence spawn plus token measurement), and one that cannot be
/// reversed without deleting a row the log still names (`add`).
#[test]
fn undo_refuses_an_operation_outside_the_closed_set_and_names_the_way_back() {
    for (setup, op, way_back) in [
        ("start", "start", "tasqx stop"),
        ("reopen", "reopen", "tasqx done"),
        ("add", "add", "tasqx cancel"),
    ] {
        let e = engine();
        let (task, _) = undo_fixture(&e);
        let by_ref = json!({ "ref": task["short_id"].clone() });
        match setup {
            "start" => {
                e.task_start(&by_ref).expect("start");
            }
            "reopen" => {
                e.task_done(&by_ref).expect("done");
                e.task_reopen(&by_ref).expect("reopen");
            }
            // `add` needs no setup: the fixture's own last event is the tag.add,
            // so add one more task and its `add` is the newest event.
            _ => {
                e.task_add(&json!({ "title": "oops" })).expect("add");
            }
        }
        let events_before = count(&e, "SELECT COUNT(*) FROM events");

        let err = e
            .event_revert_with(&json!({}))
            .expect_err("an op outside the closed set must refuse, not guess an inverse");

        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        assert!(
            err.message.contains(&format!("`{op}`")),
            "the refusal must name the operation it will not reverse: {}",
            err.message
        );
        assert!(
            err.message.contains(way_back),
            "the refusal must say what DOES take it back (expected `{way_back}`): {}",
            err.message
        );
        assert!(
            err.message.contains("tag.remove"),
            "the refusal must publish the closed set, or there is no way to learn it: {}",
            err.message
        );
        assert_eq!(
            count(&e, "SELECT COUNT(*) FROM events"),
            events_before,
            "a refused undo wrote an event — the daemon would push it as a change"
        );
    }
}

/// There is no redo, and the reason is not squeamishness: `undo` reaches only
/// the newest event, so undoing an undo would toggle one change back and forth
/// forever. The refusal has to say that, because a second `tasqx undo` is
/// exactly what a user reaches for when the first one was not enough.
#[test]
fn undoing_an_undo_refuses_rather_than_toggling_forever() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    e.tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");
    e.event_revert_with(&json!({})).expect("the first undo");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo of an undo must refuse");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("`undo`") && err.message.contains("no redo"),
        "the refusal must name the op and say there is no redo: {}",
        err.message
    );
    assert_eq!(
        e.task_get(&json!({ "ref": task["short_id"].clone() }))
            .unwrap()["tags"],
        json!(["api", "release"]),
        "the refused second undo must have changed nothing"
    );
}

/// An empty log is `not_found`, not a silent success. "There was nothing to
/// undo" and "I undid something" are different answers, and exit 4 is the only
/// thing a script can branch on.
#[test]
fn undo_on_an_empty_log_is_not_found() {
    let e = engine();
    let err = e
        .event_revert_with(&json!({}))
        .expect_err("an empty log has nothing to undo");
    assert_eq!(err.code, ErrorCode::NotFound, "{}", err.message);
    assert!(err.message.contains("nothing to undo"), "{}", err.message);
}

/// The inverses are exact because nothing can have happened since the newest
/// event — so when the store says otherwise, undo has to stop rather than write
/// a "restoration" that restores nothing. This drives the store out of step the
/// only way that is possible (an external SQLite writer) and checks the refusal
/// names the tag that is already back.
#[test]
fn undo_refuses_when_the_effect_it_would_reverse_is_already_gone() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    e.tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");
    // An external writer puts the tag back without touching the log — exactly
    // what another process editing the SQLite file does.
    e.tag_add(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.add");
    // By append order, not by id (#422), like the sibling above and like `undo`
    // itself: the row to drop is the one written LAST, and the highest id is
    // only the same row while no import has ever put a foreign one in the log.
    e.conn()
        .execute(
            "DELETE FROM events WHERE op = 'tag.add' AND rowid = (SELECT MAX(rowid) FROM events)",
            [],
        )
        .expect("drop the event so `tag.remove` is newest again");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must not report restoring a tag that is already attached");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("`api`"),
        "the refusal must name the tag that is already back: {}",
        err.message
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a refused undo wrote an event"
    );
}

/// The one inverse that writes a graph edge must run the acyclicity check every
/// other writer of that table runs, instead of inheriting "nothing can have
/// happened since" — because the three siblings beside it each decline to
/// inherit exactly that, and this is the one where being wrong is unrepairable.
///
/// An external writer inserts the REVERSE edge while the forward one is gone.
/// `dependency.add` refuses to mint that pair with `conflict`; undo restoring the
/// forward edge would mint it at exit 0, and two tasks that block each other are
/// `blocked: true` forever — no verb unblocks a cycle. This is D16's shipped
/// corruption (`store.import` skipping the same guard) arriving by a second door.
#[test]
fn undo_refuses_to_restore_a_dependency_edge_that_would_close_a_cycle() {
    let e = engine();
    let (task, blocker) = undo_fixture(&e);
    let edge = json!({
        "ref": task["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    });
    e.dependency_add(&edge).expect("dependency.add");
    e.dependency_remove(&edge).expect("dependency.remove");

    // The external SQLite writer this whole family of refusals exists for: the
    // reverse edge goes in without an event, so `dependency.remove` is still the
    // newest thing in the log and undo will aim at it.
    e.conn()
        .execute(
            "INSERT INTO dependencies (task_id, depends_on_id) \
             VALUES ((SELECT id FROM tasks WHERE short_id = ?1), \
                     (SELECT id FROM tasks WHERE short_id = ?2))",
            params![
                blocker["short_id"].as_i64().unwrap(),
                task["short_id"].as_i64().unwrap()
            ],
        )
        .expect("seed the reverse edge behind the log's back");
    // The API's own verdict on the pair, stated here rather than assumed: this
    // is the edge undo is about to be asked to write.
    let refused = e
        .dependency_add(&edge)
        .expect_err("precondition: dependency.add refuses this edge as a cycle");
    assert_eq!(refused.code, ErrorCode::Conflict, "{}", refused.message);
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must not insert an edge the API refuses as a cycle");

    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains(&format!("#{}", blocker["short_id"]))
            && err.message.contains(&format!("#{}", task["short_id"])),
        "the refusal must name both tasks in the cycle it will not close: {}",
        err.message
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM dependencies"),
        1,
        "the refused undo inserted the edge anyway — both tasks now block each other \
         and no verb unblocks a cycle"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a refused undo wrote an event"
    );
    assert_eq!(
        e.task_get(&json!({ "ref": task["short_id"].clone() }))
            .unwrap()["depends_on"],
        json!([]),
        "the store must be exactly as the refusal found it"
    );
}

/// The cost D54 now states out loud: `undo` reverses the newest *recorded*
/// event, and a command that changed nothing records nothing — so a verb that
/// answered ok while doing nothing is invisible to undo, which reaches past it.
///
/// Pinned in both directions on purpose. If `dependency.remove` on an absent
/// edge ever starts writing an event (or refusing), this test goes red and the
/// paragraph in D54, `tasqx help undo` and the module header stop being true
/// together — which is the only way a documented cost stays honest.
#[test]
fn undo_reaches_past_a_command_that_answered_ok_without_recording_anything() {
    let e = engine();
    let (task, blocker) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.annotation_add(&json!({ "ref": task["short_id"].clone(), "body": "called the plumber" }))
        .expect("annotation.add");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    // No such edge was ever added: a documented no-op that answers ok.
    e.dependency_remove(&json!({
        "ref": task["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    }))
    .expect("removing an absent edge is a no-op that answers ok, not an error");
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "precondition: the no-op recorded nothing — without that there is no cost to pin"
    );

    let out = e.event_revert_with(&json!({})).expect("undo");

    assert_eq!(
        out["reverted"]["op"], "annotation.add",
        "undo reverses the newest RECORDED event, so it reached past the no-op"
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["annotations"],
        json!([]),
        "and it really removed the older change, not merely reported it"
    );
    // The mitigation, asserted rather than assumed: this is the entire reason
    // the answer names the op and returns the text it took away instead of "ok".
    assert_eq!(
        out["restored"]["annotation"], "called the plumber",
        "a user who was aiming at the `undep` has to be able to SEE what undo hit \
         instead, and read back the note it removed"
    );
}

/// Reachability through the one seam every surface shares. The engine method
/// existing is not the same as the method being callable: `event.revert` needs a
/// `PARAMS` row (or the D33 gate refuses it) *and* a match arm (or it is
/// `unknown method`), and each half fails differently.
///
/// The empty accepted set is asserted too, because it is the scoping decision in
/// machine-readable form: a `ref` here would silently reach past whatever
/// happened elsewhere, so the published contract has to say there is none.
#[test]
fn event_revert_is_reachable_through_dispatch_and_takes_only_its_guard() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    e.tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");

    let out = dispatch(&e, "event.revert", &json!({}))
        .expect("event.revert must be dispatchable, not just implemented");
    assert_eq!(out["reverted"]["op"], "tag.remove");

    let caps = tasqx_core::capabilities();
    assert!(
        caps["methods"]
            .as_array()
            .unwrap()
            .contains(&json!("event.revert")),
        "a method a client cannot feature-detect is a method it will not call: {}",
        caps["methods"]
    );
    // #638: the optional guard, and nothing else.
    assert_eq!(
        caps["params"]["event.revert"],
        json!(["ref", "expected_rev"])
    );

    let err = dispatch(&e, "event.revert", &json!({ "limit": 1 })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("limit"), "{}", err.message);
}

// ---- D69: three results that name their own scope ---------------------------

/// `task.reopen` reports what it put back into `blocked`, the way `task.done`
/// reports what it released.
///
/// The reported failure: completing #1 answered `unblocked: [2]`, reopening it
/// answered `{short_id, status}`, and #2 went back to blocked with nothing
/// saying so. An agent that reopens a task it closed too early was removing
/// work from its own actionable set unannounced.
#[test]
fn reopen_names_the_dependents_it_put_back_into_blocked() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "blocker" })).expect("add");
    e.task_add(&json!({ "title": "dependent" })).expect("add");
    e.task_add(&json!({ "title": "unrelated" })).expect("add");
    e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
        .expect("dep");

    let done = e.task_done(&json!({ "ref": 1 })).expect("done");
    assert_eq!(done["unblocked"], json!([2]), "completing releases #2");

    let back = e.task_reopen(&json!({ "ref": 1 })).expect("reopen");
    assert_eq!(
        back["blocked"],
        json!([2]),
        "reopening the blocker puts #2 back, and has to say so"
    );
}

/// Only the dependents that actually flipped, and only the open ones.
///
/// A dependent held by a SECOND unresolved blocker was blocked before this
/// reopen and is blocked after it: nothing changed for it, so naming it would
/// be a claim the caller could not act on. A dependent that is itself done is
/// not waiting on anything.
#[test]
fn reopen_names_only_the_dependents_whose_state_actually_changed() {
    let e = Engine::open_in_memory().expect("open");
    for title in [
        "blocker",
        "other blocker",
        "flips",
        "already stuck",
        "closed",
    ] {
        e.task_add(&json!({ "title": title })).expect("add");
    }
    // #3 waits on #1 alone; #4 waits on #1 AND #2 (open); #5 waits on #1 but is done.
    e.dependency_add(&json!({ "ref": 3, "depends_on": 1 }))
        .expect("dep");
    e.dependency_add(&json!({ "ref": 4, "depends_on": 1 }))
        .expect("dep");
    e.dependency_add(&json!({ "ref": 4, "depends_on": 2 }))
        .expect("dep");
    e.dependency_add(&json!({ "ref": 5, "depends_on": 1 }))
        .expect("dep");
    e.task_done(&json!({ "ref": 1 })).expect("done blocker");
    e.task_done(&json!({ "ref": 5 })).expect("done dependent");

    let back = e.task_reopen(&json!({ "ref": 1 })).expect("reopen");
    assert_eq!(
        back["blocked"],
        json!([3]),
        "#4 was already blocked by #2 and #5 is closed; only #3 flipped"
    );
}

/// A reopen that releases nothing still answers the key, empty.
///
/// Absent-when-empty would make every client branch on presence for a list
/// that is empty most of the time — the shape D63 rejected for
/// `annotations_next_offset`.
#[test]
fn reopen_answers_an_empty_blocked_list_rather_than_omitting_it() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "alone" })).expect("add");
    e.task_done(&json!({ "ref": 1 })).expect("done");
    let back = e.task_reopen(&json!({ "ref": 1 })).expect("reopen");
    assert_eq!(back["blocked"], json!([]));
}

/// `report.summary` names the scope its totals were taken over.
///
/// The filter DSL carries `completed.after:`, so "what did this week cost" is
/// one call — and the answer came back carrying `generated` (the time of the
/// call) and nothing about the window, so a total quoted into a note could be
/// read against the wrong period by anyone who did not write the call.
#[test]
fn report_summary_echoes_the_scope_it_applied() {
    let e = Engine::open_in_memory().expect("open");
    e.project_create(&json!({ "name": "work" }))
        .expect("project");
    e.task_add(&json!({ "title": "one", "project": "work" }))
        .expect("add");
    let r = e
        .report_summary(&json!({
            "group_by": "project",
            "filter": "completed.after:2026-08-23",
            "metrics": ["count"],
        }))
        .expect("summary");
    assert_eq!(r["filter"], json!("completed.after:2026-08-23"));
    assert_eq!(
        r["all"],
        json!(false),
        "the default, stated rather than implied"
    );

    let unscoped = e
        .report_summary(&json!({ "group_by": "project", "all": true }))
        .expect("summary");
    assert_eq!(unscoped["filter"], json!(""), "no filter is a scope too");
    assert_eq!(unscoped["all"], json!(true));
}

// ---- D70: what task.list withheld, and what a blocked row waits on ----------

/// `count` is what came back, `total` is what matched, and the two differ
/// under a window.
///
/// The reported failure: `tasqx_list_tasks {"limit": 5}` on a 233-task store
/// answered `count: 5` and nothing else, so a caller that did the right thing
/// and bounded its request got a list that looked complete, could not tell 228
/// rows had been dropped, and had no way to ask for the next page.
#[test]
fn task_list_says_how_many_matched_not_only_how_many_it_returned() {
    let e = Engine::open_in_memory().expect("open");
    for i in 0..7 {
        e.task_add(&json!({ "title": format!("t{i}") }))
            .expect("add");
    }

    let whole = e.task_list(&json!({})).expect("list");
    assert_eq!(whole["count"], json!(7));
    assert_eq!(whole["total"], json!(7));
    assert_eq!(
        whole["next_offset"],
        Value::Null,
        "nothing was left out, and the key still answers"
    );

    let windowed = e.task_list(&json!({ "limit": 3 })).expect("list");
    assert_eq!(windowed["count"], json!(3), "rows returned");
    assert_eq!(windowed["total"], json!(7), "rows matched");
    assert_eq!(windowed["next_offset"], json!(3));
}

/// `offset` walks the rest, and the last page closes the walk.
#[test]
fn task_list_offset_walks_to_the_end_and_then_says_so() {
    let e = Engine::open_in_memory().expect("open");
    for i in 0..5 {
        e.task_add(&json!({ "title": format!("t{i}") }))
            .expect("add");
    }
    let page = e
        .task_list(&json!({ "limit": 2, "offset": 4 }))
        .expect("list");
    assert_eq!(page["count"], json!(1), "one row is all that is left");
    assert_eq!(page["total"], json!(5));
    assert_eq!(page["next_offset"], Value::Null);

    let past_the_end = e.task_list(&json!({ "offset": 99 })).expect("list");
    assert_eq!(past_the_end["count"], json!(0));
    assert_eq!(
        past_the_end["total"],
        json!(5),
        "the match count still stands"
    );
    assert_eq!(past_the_end["next_offset"], Value::Null);
}

/// Walking `next_offset` to the end returns every row exactly once, over a
/// sort whose key ties across every task.
///
/// The end-to-end half of the ordering contract. The half that can actually
/// go red — that `compare_by` never calls two distinct tasks equal — is pinned
/// on the comparator itself in `engine/tests/list_sort.rs`, because Rust's sort is stable and
/// the load order is fixed within a session, so a missing tiebreak is not
/// observable from out here. Both halves are the point: this one would keep
/// passing against a comparator that cannot support paging at all.
#[test]
fn paging_over_a_sort_that_is_all_ties_shows_every_row_exactly_once() {
    let e = Engine::open_in_memory().expect("open");
    for i in 0..8 {
        e.task_add(&json!({ "title": format!("same-{i}"), "priority": "M" }))
            .expect("add");
    }
    let mut seen: Vec<i64> = Vec::new();
    let mut offset = 0u64;
    loop {
        let page = e
            .task_list(&json!({ "sort": ["priority"], "limit": 3, "offset": offset }))
            .expect("list");
        for t in page["tasks"].as_array().expect("rows") {
            seen.push(t["short_id"].as_i64().expect("short_id"));
        }
        match page["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    let mut sorted = seen.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(seen.len(), 8, "no row was skipped or repeated: {seen:?}");
    assert_eq!(sorted.len(), 8, "no duplicates: {seen:?}");
}

/// `depends_on` is reachable from `task.list`, and only when asked for.
///
/// `blocked` has been on every row since it was carried out of the filter, and
/// what a row is blocked BY was on none of them: `task.get` was the only
/// source, at up to 23 KB a call, so "what is blocked, and by what" cost one
/// call plus one per blocked row. It stays out of the default projection on
/// purpose — the edge list costs a statement and an array per row on the
/// response that was already the largest thing this server sends.
#[test]
fn depends_on_is_projectable_from_task_list_and_absent_by_default() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "first" })).expect("add");
    e.task_add(&json!({ "title": "second" })).expect("add");
    e.task_add(&json!({ "title": "third" })).expect("add");
    e.dependency_add(&json!({ "ref": 3, "depends_on": 1 }))
        .expect("dep");
    e.dependency_add(&json!({ "ref": 3, "depends_on": 2 }))
        .expect("dep");

    let projected = e
        .task_list(
            &json!({ "fields": ["short_id", "blocked", "depends_on"], "sort": ["short_id"] }),
        )
        .expect("list");
    let rows = projected["tasks"].as_array().expect("rows");
    let third = rows.iter().find(|t| t["short_id"] == json!(3)).expect("#3");
    assert_eq!(third["blocked"], json!(true));
    assert_eq!(
        third["depends_on"],
        json!([1, 2]),
        "short_ids, the way task.get names them"
    );
    let first = rows.iter().find(|t| t["short_id"] == json!(1)).expect("#1");
    assert_eq!(first["depends_on"], json!([]), "no edges is an answer");

    let default_row = &e.task_list(&json!({})).expect("list")["tasks"][0];
    assert!(
        default_row.get("depends_on").is_none(),
        "the default projection stays as cheap as it was: {default_row}"
    );
    assert!(
        default_row.get("blocked").is_some(),
        "`blocked` is still on every row"
    );
}

// ---- #638: the board's guarded writes ---------------------------------------

fn rev(e: &Engine, sid: i64) -> i64 {
    e.task_get(&json!({ "ref": sid })).unwrap()["_rev"]
        .as_i64()
        .unwrap()
}

/// The lifecycle verbs take `task.modify`'s `expected_rev`: a stale one is a
/// `conflict` that writes nothing, a current one lands and moves the rev by
/// exactly one — the step the board's Undo counts on.
#[test]
fn every_lifecycle_verb_honours_expected_rev() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "guarded" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    type Verb = fn(&Engine, &Value) -> Result<Value, tasqx_core::ApiError>;
    let steps: [(&str, Verb); 5] = [
        ("start", Engine::task_start),
        ("stop", Engine::task_stop),
        ("done", Engine::task_done),
        ("reopen", Engine::task_reopen),
        ("cancel", Engine::task_cancel),
    ];
    for (name, verb) in steps {
        let at = rev(&e, sid);
        let events = count(&e, "SELECT COUNT(*) FROM events");
        let err = verb(&e, &json!({ "ref": sid, "expected_rev": at - 1 }))
            .expect_err(&format!("{name} with a stale rev must refuse"));
        assert_eq!(err.code, ErrorCode::Conflict, "{name}");
        assert_eq!(err.data.as_ref().unwrap()["current"], json!(at), "{name}");
        assert_eq!(
            count(&e, "SELECT COUNT(*) FROM events"),
            events,
            "{name}: nothing written"
        );
        verb(&e, &json!({ "ref": sid, "expected_rev": at }))
            .unwrap_or_else(|err| panic!("{name} at the current rev: {}", err.message));
        assert_eq!(rev(&e, sid), at + 1, "{name} moves the rev by one");
    }
}

/// `event.revert {ref, expected_rev}` undoes only when the newest event is that
/// task's and the task is still at that rev, so a board's Undo can never take
/// back somebody else's later write.
#[test]
fn a_guarded_undo_refuses_when_anything_happened_since() {
    let e = engine();
    let a = e.task_add(&json!({ "title": "mine" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "theirs" })).unwrap()["short_id"].clone();
    e.task_modify(&json!({ "ref": a, "set": { "priority": "H" } }))
        .unwrap();
    let mine = rev(&e, a.as_i64().unwrap());

    let stale = e
        .event_revert_with(&json!({ "ref": a, "expected_rev": mine - 1 }))
        .expect_err("a stale rev refuses");
    assert_eq!(stale.code, ErrorCode::Conflict);

    e.task_modify(&json!({ "ref": b, "set": { "priority": "L" } }))
        .unwrap();
    let other = e
        .event_revert_with(&json!({ "ref": a, "expected_rev": mine }))
        .expect_err("the newest event is another task's");
    assert_eq!(other.code, ErrorCode::Conflict);
    assert_eq!(
        e.task_get(&json!({ "ref": b })).unwrap()["priority"],
        "L",
        "the other task's write stands"
    );

    let lone = e
        .event_revert_with(&json!({ "expected_rev": mine }))
        .expect_err("expected_rev needs its ref");
    assert_eq!(lone.code, ErrorCode::BadRequest);

    let fresh = e.task_add(&json!({ "title": "undo me" })).unwrap()["short_id"].clone();
    e.task_modify(&json!({ "ref": fresh, "set": { "priority": "M" } }))
        .unwrap();
    let at = rev(&e, fresh.as_i64().unwrap());
    let out = e
        .event_revert_with(&json!({ "ref": fresh, "expected_rev": at }))
        .expect("the newest event is this task's, at this rev");
    assert_eq!(out["reverted"]["op"], "modify");
    assert!(e.task_get(&json!({ "ref": fresh })).unwrap()["priority"].is_null());
}

/// The envelope's `actor` lands in the `events.actor` column of every event the
/// call writes; without one the column says `user`, as it always has.
#[test]
fn the_envelope_actor_is_written_to_the_events_it_causes() {
    let e = engine();
    let out = handle_envelope(
        &e,
        r#"{"tasqx":"1","id":1,"actor":"board","method":"task.add","params":{"title":"dragged"}}"#,
    );
    assert_eq!(out["ok"], json!(true), "{out}");
    handle_envelope(
        &e,
        r#"{"tasqx":"1","id":2,"method":"task.add","params":{"title":"typed"}}"#,
    );
    let actors: Vec<String> = e
        .conn()
        .prepare("SELECT actor FROM events ORDER BY rowid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(actors, ["board", "user"]);

    for bad in [r#""""#, "7", &format!("\"{}\"", "x".repeat(65))] {
        let env = format!(
            r#"{{"tasqx":"1","id":3,"actor":{bad},"method":"task.add","params":{{"title":"x"}}}}"#
        );
        let out = handle_envelope(&e, &env);
        assert_eq!(out["ok"], json!(false), "actor {bad} must refuse: {out}");
    }
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        2,
        "nothing written"
    );
}

// ---- #639: the card panel's guarded writes ----------------------------------

/// `check.set`, `annotation.add`, `dependency.add` and `dependency.remove` take
/// the same `expected_rev`: stale is a `conflict` that writes nothing, current
/// lands and moves the rev by exactly one.
#[test]
fn the_panel_writes_honour_expected_rev() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "edited" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    let other = e.task_add(&json!({ "title": "blocker" })).unwrap()["short_id"].clone();
    let check = e
        .check_add(&json!({ "ref": sid, "body": "it works" }))
        .unwrap()["check"]["id"]
        .clone();
    let calls: [(&str, Value); 5] = [
        (
            "check.set",
            json!({ "ref": sid, "check_id": check, "state": "passed" }),
        ),
        (
            "annotation.add",
            json!({ "ref": sid, "body": "names crates/x.rs" }),
        ),
        ("dependency.add", json!({ "ref": sid, "depends_on": other })),
        (
            "dependency.remove",
            json!({ "ref": sid, "depends_on": other }),
        ),
        ("dependency.add", json!({ "ref": sid, "depends_on": other })),
    ];
    for (method, params) in calls {
        let at = rev(&e, sid);
        let events = count(&e, "SELECT COUNT(*) FROM events");
        let mut stale = params.clone();
        stale["expected_rev"] = json!(at - 1);
        let err = dispatch(&e, method, &stale).expect_err("a stale rev must refuse");
        assert_eq!(err.code, ErrorCode::Conflict, "{method}");
        assert_eq!(err.data.as_ref().unwrap()["current"], json!(at), "{method}");
        assert_eq!(
            count(&e, "SELECT COUNT(*) FROM events"),
            events,
            "{method}: nothing written"
        );
        let mut fresh = params;
        fresh["expected_rev"] = json!(at);
        dispatch(&e, method, &fresh).unwrap_or_else(|err| panic!("{method}: {}", err.message));
        assert_eq!(rev(&e, sid), at + 1, "{method} moves the rev by one");
    }
}
