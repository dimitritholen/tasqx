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
    assert!(who[1].starts_with("claude-code:"), "{who:?}");
    assert!(who[2].starts_with("claude-code:"), "{who:?}");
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
    assert_eq!(state(0).0, "refused");
    let way_back = format!("tasqx cancel {a}");
    assert!(state(0).1.as_str().unwrap().contains(&way_back));

    call(&e, "tag.add", json!({ "ref": a, "tags": ["x"] })).expect("tag");
    assert_eq!(state(0), (json!("undoable"), Value::Null));
    assert_eq!(state(1).0, "older");

    call(&e, "event.revert", json!({})).expect("undo");
    assert_eq!(state(0).0, "undo");
    assert_eq!(state(1).0, "undone");
}

/// `event.revert` takes back the note alone, and the task stays.
#[test]
fn a_step_that_is_only_partly_undone_says_so() {
    let e = engine();
    let params = json!({ "title": "first", "annotation": "a note" });
    call(&e, "task.add", params).expect("add");
    let step = &steps(&e)[0];
    assert_eq!(ops(step), ["add", "annotation.add"]);
    assert_eq!(step["state"], "undoable_in_part");
    assert!(step["why"].as_str().unwrap().contains("the last of them"));

    call(&e, "event.revert", json!({})).expect("undo");
    assert_eq!(steps(&e)[1]["state"], "undone_in_part");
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
        json!({ "count": 0, "last_is_a_step": false, "steps": [] })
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
