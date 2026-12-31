//! D390: every call that writes is one numbered step, with who made it.

mod common;

use common::{add, call, engine};
use serde_json::{json, Value};
use tasqx_core::mcp::{McpServer, Scope};
use tasqx_core::{handle_envelope, Engine};

fn steps(e: &Engine) -> Vec<Value> {
    let answer = call(e, "event.steps", json!({})).expect("event.steps");
    answer["steps"].as_array().expect("steps").clone()
}

fn ops(step: &Value) -> Vec<&str> {
    let events = step["events"].as_array().expect("events");
    events.iter().filter_map(|e| e["op"].as_str()).collect()
}

/// Every row of every table, the ones that no export has included.
fn whole(e: &Engine) -> Vec<String> {
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND sql NOT LIKE '%VIRTUAL%'";
    let mut tables = e.conn().prepare(sql).expect("tables");
    let tables = tables
        .query_map([], |r| r.get::<_, String>(0))
        .expect("names");
    let mut rows = Vec::new();
    for table in tables.map(Result::unwrap) {
        let sql = format!("SELECT rowid, * FROM {table}");
        let Ok(mut all) = e.conn().prepare(&sql) else {
            continue; // Without a rowid: the text index's own.
        };
        let n = all.column_count();
        let read = |r: &rusqlite::Row| {
            let cells = (0..n).map(|i| r.get_ref(i).map(|v| format!("{v:?}")));
            cells.collect::<Result<Vec<_>, _>>()
        };
        for row in all.query_map([], read).expect("rows") {
            rows.push(format!("{table} {}", row.expect("row").join(" ")));
        }
    }
    rows
}

fn kept(e: &Engine) -> i64 {
    let sql = "SELECT COUNT(*) FROM undone_notes";
    e.conn().query_row(sql, [], |r| r.get(0)).expect("count")
}

#[test]
fn one_call_is_one_step_with_all_it_wrote() {
    let e = engine();
    let (a, b) = (add(&e, "first"), add(&e, "second"));
    call(&e, "task.start", json!({ "ref": a })).expect("start");
    call(&e, "task.get", json!({ "ref": a })).expect("a read");
    call(&e, "task.start", json!({ "ref": b })).expect("start, stopping the first");

    let all = steps(&e);
    let numbers: Vec<_> = all.iter().map(|s| s["step"].as_i64().unwrap()).collect();
    assert_eq!(numbers, [4, 3, 2, 1], "a read takes no number");
    let mut wrote = ops(&all[0]);
    wrote.sort_unstable();
    assert_eq!(wrote, ["start", "stop"]);
    assert_eq!(all[0]["tasks"].as_array().unwrap().len(), 2);
}

/// What the envelope answers beside `result`.
fn answered(e: &Engine, method: &str, params: Value) -> Option<Value> {
    let request = json!({ "tasqx": "1", "method": method, "params": params });
    let answer = handle_envelope(e, &request.to_string());
    assert_eq!(answer["ok"], true, "{method}: {answer}");
    answer.get("step").cloned()
}

#[test]
fn an_answer_says_which_step_the_call_wrote() {
    let e = engine();
    let a = add(&e, "first");
    let note = json!({ "ref": a, "body": "a note" });
    assert_eq!(answered(&e, "annotation.add", note), Some(json!(2)));
    let bulk = json!({ "tasks": [{ "ref": a }], "changes": [
        { "method": "tag.add", "params": { "tags": ["x"] } }] });
    let mut rehearsal = bulk.clone();
    rehearsal["dry_run"] = json!(true);
    assert_eq!(answered(&e, "task.bulk", rehearsal), None);
    assert_eq!(answered(&e, "task.bulk", bulk), Some(json!(3)));
    // The undo and the redo are steps too: this is the number of theirs.
    assert_eq!(answered(&e, "event.revert", json!({})), Some(json!(4)));
    assert_eq!(answered(&e, "event.redo", json!({})), Some(json!(5)));
    assert_eq!(steps(&e)[0]["step"], 5);
}

#[test]
fn an_answer_names_no_step_when_the_call_wrote_nothing() {
    let e = engine();
    let a = add(&e, "first");
    call(&e, "annotation.add", json!({ "ref": a, "body": "same" })).expect("note");
    let task = call(&e, "task.get", json!({ "ref": a })).expect("get");
    let id = &task["annotations"][0]["id"];
    let same = json!({ "ref": a, "annotation_id": id, "body": "same" });
    assert_eq!(answered(&e, "annotation.update", same), None);
    assert_eq!(answered(&e, "task.get", json!({ "ref": a })), None);
    // It rehearses an undo and a redo, and keeps neither.
    call(&e, "event.revert", json!({})).expect("undo");
    assert_eq!(answered(&e, "event.steps", json!({})), None);
    // Of a task that runs already, only that a branch was seen: no step in the list.
    let b = add(&e, "second");
    call(&e, "task.start", json!({ "ref": b })).expect("start");
    let newest = steps(&e)[0]["step"].clone();
    let seen = json!({ "event": "opened", "branch": format!("task/{b}-x"),
                       "pr": "https://github.com/o/r/pull/7" });
    assert_eq!(answered(&e, "git.event", seen), None);
    assert_eq!(steps(&e)[0]["step"], newest);
}

#[test]
fn the_log_says_which_events_one_step_wrote() {
    let e = engine();
    let a = add(&e, "first");
    let changes = json!([
        { "method": "task.modify", "params": { "set": { "priority": "H" } } },
        { "method": "tag.add", "params": { "tags": ["x"] } }]);
    let both = json!({ "tasks": [{ "ref": a }], "changes": changes });
    call(&e, "task.bulk", both).expect("bulk");
    call(&e, "event.revert", json!({})).expect("undo");
    call(&e, "event.revert", json!({})).expect("undo the add");
    let log = call(&e, "event.list", json!({ "ops": ["undo"] })).expect("log");
    let of = |n: usize| log["events"][n]["step"].as_i64();
    assert_eq!([of(0), of(1), of(2)], [Some(4), Some(3), Some(3)]);
    e.conn()
        .execute("UPDATE events SET step = NULL", [])
        .expect("as an older tasqx wrote them");
    let log = call(&e, "event.list", json!({})).expect("log");
    assert_eq!(log["events"][0].get("step"), Some(&Value::Null));
}

#[test]
fn a_refused_call_takes_no_number() {
    let e = engine();
    let a = add(&e, "first");
    let before = steps(&e).len();
    for set in [json!({ "due": "nonsense" }), json!({ "project": "none" })] {
        call(&e, "task.modify", json!({ "ref": a, "set": set })).expect_err("refused");
    }
    call(&e, "tag.add", json!({ "ref": a, "tags": ["x"] })).expect("tag");
    let all = steps(&e);
    assert_eq!(all.len(), before + 1);
    assert_eq!(all[0]["step"], 2);
}

#[test]
fn the_screens_are_one_person_and_each_agent_is_its_own() {
    let e = engine();
    let a = add(&e, "first");
    for actor in ["board", "nightly"] {
        let tag = json!({ "ref": a, "tags": [actor] });
        let envelope = json!({ "tasqx": "1", "method": "tag.add", "params": tag, "actor": actor });
        assert_eq!(handle_envelope(&e, &envelope.to_string())["ok"], true);
    }
    let agents = [
        McpServer::new(&e, Scope::Write),
        McpServer::new(&e, Scope::Write),
    ];
    for (i, agent) in agents.iter().enumerate() {
        let info = json!({ "name": "claude-code", "version": "2" });
        rpc(
            agent,
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "clientInfo": info }),
        );
        let args = json!({ "ref": a, "body": format!("note {i}") });
        rpc(
            agent,
            "tools/call",
            json!({ "name": "tasqx_annotate_task", "arguments": args }),
        );
    }
    // A claim is logged under its holder; the step stays with the caller.
    call(&e, "task.claim", json!({ "ref": a, "actor": "holder-1" })).expect("claim");

    let who: Vec<String> = steps(&e)
        .iter()
        .map(|s| s["actor"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(who.len(), 6);
    assert_eq!([&who[0], &who[4], &who[5]], ["user"; 3], "{who:?}");
    assert_eq!(who[3], "nightly");
    let session = |who: &str| who.strip_prefix("mcp:claude-code:").map(str::len);
    assert_eq!(
        [session(&who[1]), session(&who[2])],
        [Some(36); 2],
        "{who:?}"
    );
    assert_ne!(who[1], who[2], "two sessions of one client");
}

fn rpc(agent: &McpServer, method: &str, params: Value) {
    let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let answer = agent.handle_message(&msg).expect("an answer");
    assert!(answer["error"].is_null(), "{answer}");
    assert_ne!(answer["result"]["isError"], true, "{answer}");
}

#[test]
fn a_step_says_whether_undo_takes_it_back_now() {
    let e = engine();
    let a = add(&e, "first");
    let state = |i: usize| {
        let step = &steps(&e)[i];
        (step["state"].clone(), step["why"].clone())
    };
    call(&e, "task.claim", json!({ "ref": a })).expect("claim");
    assert_eq!(state(0).0, "refused");
    let way_back = format!("tasqx release {a}");
    assert!(state(0).1.as_str().unwrap().contains(&way_back));

    call(&e, "tag.add", json!({ "ref": a, "tags": ["x"] })).expect("tag");
    assert_eq!(state(0), (json!("undoable"), Value::Null));
    let state_of = |step: i64| {
        let all = steps(&e);
        let row = all.iter().find(|s| s["step"] == step);
        row.expect("listed")["state"].clone()
    };
    assert_eq!(state_of(1), "refused");

    call(&e, "event.revert", json!({})).expect("undo");
    assert_eq!(state(0).0, "redoable");
    assert_eq!(state(1).0, "undone");
}

/// The promotion of a note has no undo, so the task it made stays too.
#[test]
fn a_step_goes_back_as_a_whole_or_not_at_all() {
    let e = engine();
    let note = call(&e, "note.add", json!({ "body": "first\n\nmore" })).expect("note");
    let params = json!({ "id": note["id"], "to": "task" });
    call(&e, "note.promote", params).expect("promote");
    let step = &steps(&e)[0];
    assert!(ops(step).contains(&"add"), "{step}");
    assert_eq!(step["state"], "refused");

    let before = whole(&e);
    let error = call(&e, "event.revert", json!({})).expect_err("promote");
    assert!(error.message.contains("tasqx cancel"), "{}", error.message);
    assert_eq!(whole(&e), before);
}

#[test]
fn a_done_and_the_next_task_it_made_are_undone_as_one_step() {
    let e = engine();
    let weekly = json!({ "title": "w", "due": "tomorrow", "recurrence": "every week" });
    let made = call(&e, "task.add", weekly).expect("add");
    call(&e, "task.done", json!({ "ref": made["short_id"] })).expect("done");
    let step = &steps(&e)[0];
    assert_eq!(ops(step), ["done", "add"]);
    assert_eq!(step["state"], "undoable");
    call(&e, "event.revert", json!({})).expect("as the step said");

    let noted = json!({ "ref": made["short_id"], "annotation": "a note" });
    call(&e, "task.done", noted).expect("done with a note");
    let step = &steps(&e)[0];
    assert_eq!(ops(step), ["annotation.add", "done", "add"]);
    assert_eq!(step["state"], "undoable");
    let undone = call(&e, "event.revert", json!({})).expect("the whole step");
    let gone: Vec<_> = undone["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .collect();
    assert_eq!(gone[0]["reverted"]["op"], "done");
    assert_eq!(gone[1]["reverted"]["op"], "annotation.add");
    let task = call(&e, "task.get", json!({ "ref": 1 })).expect("get");
    assert_eq!(task["status"], "pending");
    assert_eq!(task["annotations"], json!([]));
    assert_eq!(undone["_rev"], task["_rev"], "after the whole step");
}

#[test]
fn an_import_makes_no_step_and_no_step_leaves_the_store() {
    let (from, into) = (engine(), engine());
    add(&from, "first");
    let mut doc = call(&from, "store.export", json!({})).expect("export");
    assert!(doc["events"][0].get("step").is_none(), "{doc}");
    doc["merge"] = json!(true);
    call(&into, "store.import", doc).expect("import");
    let answer = call(&into, "event.steps", json!({})).expect("event.steps");
    assert_eq!(
        answer,
        json!({ "count": 0, "next": null, "redo": null, "steps": [] })
    );
}

/// D113: the text a redo needs is in this store alone, and a merge leaves it,
/// until somebody removes the note by its id.
#[test]
fn the_text_of_an_undone_note_stays_here_until_it_is_removed() {
    let (e, other) = (engine(), engine());
    let a = add(&e, "first");
    let note = json!({ "ref": a, "body": "a secret" });
    let note = call(&e, "annotation.add", note).expect("note");
    call(&e, "event.revert", json!({})).expect("undo");
    let export = |e: &Engine| call(e, "store.export", json!({})).expect("export");
    for (into, from) in [(&other, &e), (&e, &other)] {
        let mut doc = export(from);
        assert!(!doc.to_string().contains("a secret"));
        doc["merge"] = json!(true);
        call(into, "store.import", doc).expect("merge");
    }
    assert_eq!((kept(&e), kept(&other)), (1, 0));

    let gone = json!({ "ref": a, "annotation_id": note["annotation"]["id"] });
    call(&e, "annotation.remove", gone.clone()).expect("the text goes");
    assert_eq!(kept(&e), 0);
    call(&e, "annotation.remove", gone).expect_err("nothing is left");
}

#[test]
fn a_modify_records_what_each_column_held_before_and_after() {
    let e = engine();
    let a = add(&e, "first");
    call(&e, "task.start", json!({ "ref": a })).expect("start");
    let set = json!({ "title": "new", "tracked": "1h", "status": "cancelled" });
    call(&e, "task.modify", json!({ "ref": a, "set": set })).expect("modify");
    let payload = &steps(&e)[0]["events"][0]["payload"];
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&payload["before"]), keys(&payload["after"]));
    assert_eq!(payload["before"]["title"], "first");
    assert_eq!(payload["after"]["title"], "new");
    assert_eq!(payload["after"]["status"], "cancelled");
    assert_eq!(payload["after"]["active_since"], Value::Null);
    assert!(payload["after"]["tracked_seconds"].as_i64().unwrap() >= 3600);
}

/// Whatever an agent calls itself, it is not the person (D390).
#[test]
fn an_agent_that_calls_itself_user_is_not_the_person() {
    let e = engine();
    let agent = McpServer::new(&e, Scope::Write);
    for name in ["user", "board"] {
        let args = json!({ "ref": add(&e, name), "actor": name, "keep": true });
        let params = json!({ "name": "tasqx_start_task", "arguments": args });
        rpc(&agent, "tools/call", params);
        assert_eq!(steps(&e)[0]["actor"], format!("mcp:{name}"));
    }
}

/// `memory.import` and `memory.refresh` bring in files, as `store.import` does,
/// and the envelope of the daemon runs them past `dispatch`.
#[test]
fn reading_files_into_memory_is_no_step_on_either_path() {
    let e = engine();
    let dir = tasqx_scratch::dir("steps-files");
    let path = dir.join("a.md");
    let body = || call(&e, "memory.list", json!({})).expect("list")["docs"][0]["_rev"].clone();
    let mut revs = Vec::new();
    for (method, params) in [
        ("memory.import", json!({ "path": path })),
        ("memory.refresh", json!({})),
    ] {
        std::fs::write(&path, format!("# a\n\n{method} dispatched")).expect("write");
        call(&e, method, params.clone()).expect("dispatched");
        revs.push(body());
        std::fs::write(&path, format!("# a\n\n{method} in an envelope")).expect("write");
        let envelope = json!({ "tasqx": "1", "method": method, "params": params });
        let answer = handle_envelope(&e, &envelope.to_string());
        assert_eq!(answer["ok"], true, "{answer}");
        revs.push(body());
    }
    revs.dedup();
    assert_eq!(revs.len(), 4, "each call changed the doc: {revs:?}");
    assert_eq!(steps(&e), Vec::<Value>::new());
}

/// The commit seen and the start it caused are one call. `undo` looks past the
/// commit, so a call that only saw one is not in the list.
#[test]
fn a_seen_commit_belongs_to_the_step_of_its_call() {
    let e = engine();
    let a = add(&e, "first");
    let event = |kind: &str| {
        let params = json!({ "event": kind, "branch": format!("task/{a}-x"),
                             "pr": "https://github.com/o/r/pull/7" });
        call(&e, "git.event", params).expect("git.event")
    };
    event("opened");
    assert_eq!(ops(&steps(&e)[0]), ["git.ref", "start"]);

    call(&e, "tag.add", json!({ "ref": a, "tags": ["x"] })).expect("tag");
    e.conn()
        .execute("UPDATE events SET op = 'git.ref' WHERE op = 'start'", [])
        .expect("a call whose start failed");
    let all = steps(&e);
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(all[0]["state"], "undoable");
}

/// A call can commit twice, and another connection's step can land between.
#[test]
fn the_step_that_wrote_last_is_the_newest() {
    let e = engine();
    let a = add(&e, "first");
    for tag in ["x", "y", "z"] {
        call(&e, "tag.add", json!({ "ref": a, "tags": [tag] })).expect("tag");
    }
    e.conn()
        .execute("UPDATE events SET step = 2 WHERE step = 4", [])
        .expect("the second write of step 2");
    let newest = call(&e, "event.steps", json!({ "limit": 1 })).expect("event.steps");
    assert_eq!(newest["steps"][0]["step"], 2);
    assert_eq!(newest["steps"][0]["state"], "undoable");
    let order: Vec<_> = steps(&e).iter().map(|s| s["step"].clone()).collect();
    assert_eq!(order, [2, 3, 1]);
    call(&e, "event.revert", json!({})).expect("undo");
    assert_eq!(steps(&e)[1]["state"], "undone");
}

/// `event.steps` asks what `event.revert` asks, so it promises no undo that is
/// refused, and says the same reason.
#[test]
fn a_step_that_undo_refuses_now_is_not_undoable() {
    let e = engine();
    let refused = |why: &str| {
        let step = &steps(&e)[0];
        let this = json!({ "step": step["step"] });
        let error = call(&e, "event.revert", this).expect_err("refused");
        assert_eq!(step["state"], "refused", "{step}");
        assert_eq!(step["why"], error.message);
        assert!(error.message.contains(why), "{}", error.message);
    };
    call(&e, "project.create", json!({ "name": "old" })).expect("project");
    call(&e, "project.create", json!({ "name": "new" })).expect("project");
    let a = add(&e, "first");
    let b = add(&e, "second");
    call(
        &e,
        "task.modify",
        json!({ "ref": a, "set": { "project": "old" } }),
    )
    .expect("modify");
    call(&e, "project.archive", json!({ "name": "old" })).expect("archive");
    call(
        &e,
        "task.modify",
        json!({ "ref": a, "set": { "project": "new" } }),
    )
    .expect("modify");
    refused("archived");

    call(&e, "task.start", json!({ "ref": a })).expect("start");
    call(&e, "task.start", json!({ "ref": b, "keep": true })).expect("start");
    call(&e, "task.done", json!({ "ref": a })).expect("done");
    refused("one holder runs one task at a time");
    call(&e, "task.done", json!({ "ref": b })).expect("done");
    assert_eq!(steps(&e)[0]["state"], "undoable");
}

/// `event.steps` runs the undo to see whether it is refused, and keeps nothing
/// of it.
#[test]
fn asking_what_can_be_undone_writes_nothing() {
    let e = engine();
    let (a, b, c) = (add(&e, "first"), add(&e, "second"), add(&e, "third"));
    let note = call(&e, "annotation.add", json!({ "ref": b, "body": "n" })).expect("note");
    let note = &note["annotation"]["id"];
    call(&e, "dependency.add", json!({ "ref": a, "depends_on": c })).expect("dep");
    call(&e, "task.start", json!({ "ref": b })).expect("start");
    for (method, params) in [
        ("task.stop", json!({ "ref": b })),
        (
            "task.modify",
            json!({ "ref": a, "set": { "priority": "H" } }),
        ),
        ("tag.add", json!({ "ref": a, "tags": ["x"] })),
        ("tag.remove", json!({ "ref": a, "tags": ["x"] })),
        ("dependency.remove", json!({ "ref": a, "depends_on": c })),
        ("annotation.add", json!({ "ref": a, "body": "m" })),
        (
            "annotation.update",
            json!({ "ref": b, "annotation_id": note, "body": "o" }),
        ),
        (
            "annotation.move",
            json!({ "ref": b, "annotation_id": note, "to": a }),
        ),
        (
            "task.adjust_tracked",
            json!({ "ref": a, "delta": "+30m", "reason": "r" }),
        ),
        ("task.done", json!({ "ref": b })),
        ("task.cancel", json!({ "ref": a })),
    ] {
        call(&e, method, params).expect(method);
        let before = whole(&e);
        let step = &steps(&e)[0];
        assert_eq!(whole(&e), before, "{method}");
        assert_eq!(step["state"], "undoable", "{method}: {step}");
        if method == "annotation.move" {
            assert_eq!(step["tasks"].as_array().unwrap().len(), 2, "{step}");
        }
    }
}

/// A commit seen on the next task bumps its rev with an event that `undo` looks
/// past, so the completion is still the last change and `undo` refuses it. That
/// refusal comes after other writes of the undo.
#[test]
fn a_completion_whose_next_task_was_touched_is_not_undoable() {
    let e = engine();
    let weekly = json!({ "title": "w", "due": "tomorrow", "recurrence": "every week" });
    let made = call(&e, "task.add", weekly).expect("add");
    let done = call(&e, "task.done", json!({ "ref": made["short_id"] })).expect("done");
    assert!(!done["spawned"].is_null(), "{done}");
    let next = "UPDATE tasks SET rev = rev + 1 WHERE short_id = 2";
    assert_eq!(e.conn().execute(next, []).expect("the commit"), 1);

    let before = whole(&e);
    let step = &steps(&e)[0];
    assert_eq!(whole(&e), before, "a refusal halfway leaves nothing either");
    let this = json!({ "step": step["step"] });
    let error = call(&e, "event.revert", this).expect_err("touched");
    assert!(error.message.contains("spawned #2"), "{}", error.message);
    assert_eq!(step["state"], "refused", "{step}");
    assert_eq!(step["why"], error.message);
}

/// A refusal is one by where it comes from and not by its words.
#[test]
fn a_project_name_cannot_pass_for_an_undo_that_works() {
    let e = engine();
    let name = "attempt to write a readonly database";
    for project in [name, "new"] {
        call(&e, "project.create", json!({ "name": project })).expect("project");
    }
    let a = add(&e, "first");
    let to = |project: &str| {
        let set = json!({ "ref": a, "set": { "project": project } });
        call(&e, "task.modify", set).expect("modify")
    };
    to(name);
    call(&e, "project.archive", json!({ "name": name })).expect("archive");
    to("new");
    assert_eq!(steps(&e)[0]["state"], "refused");
}

/// `next` is about the store and not about the page.
#[test]
fn a_page_of_no_steps_still_says_where_undo_starts() {
    let e = engine();
    add(&e, "first");
    let none = call(&e, "event.steps", json!({ "limit": 0 })).expect("event.steps");
    let all = json!({ "count": 0, "next": 1, "redo": null, "steps": [] });
    assert_eq!(none, all);
}

/// Replacing the store drops the tombstone of an undone note, and with it the
/// only way to name the text that is kept for a redo.
#[test]
fn replacing_the_store_takes_the_text_of_an_undone_note_along() {
    let e = engine();
    let a = add(&e, "first");
    call(
        &e,
        "annotation.add",
        json!({ "ref": a, "body": "a secret" }),
    )
    .expect("note");
    call(&e, "event.revert", json!({})).expect("undo");
    assert_eq!(kept(&e), 1);
    let doc = call(&e, "store.export", json!({})).expect("export");
    call(&e, "store.import", doc).expect("import");
    assert_eq!(kept(&e), 0);
}

/// The undo it runs needs the write lock, and is never part of the work of
/// somebody else.
#[test]
fn a_locked_store_answers_the_list_as_it_answers_a_write() {
    let dir = tasqx_scratch::dir("steps-locked");
    let db = dir.join("tasks.db");
    let e = Engine::open(db.to_str().expect("utf-8")).expect("open");
    e.conn().busy_timeout(std::time::Duration::ZERO).unwrap();
    add(&e, "first");
    let other = rusqlite::Connection::open(&db).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");
    let write = call(&e, "task.add", json!({ "title": "t" })).expect_err("locked");
    let list = call(&e, "event.steps", json!({})).expect_err("locked");
    assert_eq!((list.code, list.message), (write.code, write.message));
    other.execute_batch("ROLLBACK").expect("unlock");

    e.conn().execute_batch("BEGIN").expect("begin");
    call(&e, "event.steps", json!({})).expect_err("in a transaction");
    e.conn().execute_batch("COMMIT").expect("still open");
    assert_eq!(steps(&e)[0]["state"], "undoable");
}
