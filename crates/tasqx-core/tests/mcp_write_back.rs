//! A body a tool answered cut never replaces the stored one unless the caller
//! says so (D241, D305, D332).

mod common;

use common::{engine, is_error, json_of, mcp_call as call, ok, recovered, text_of};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// Bytes that grow on the wire and characters of several bytes, so a cut by
/// serialized size and a cut by body bytes land in different places.
const ESCAPED: &str = "\"\\\u{1}😺";

/// D332: a body that a tool answered shorter than it is stored is refused when
/// it is written back unchanged, whatever its bytes cost on the wire, and the
/// refusal names a read that answers it whole.
#[test]
fn a_cut_body_written_back_never_replaces_the_stored_one() {
    // Over the default cap, and under it with an answer that is over the budget.
    for body in [ESCAPED.repeat(5_000), "\"\n".repeat(8_000)] {
        let e = engine();
        ok(&e, "task.add", json!({ "title": "one" }));
        let server = McpServer::new(&e, Scope::Write);
        let answer = |tool: &str, args: Value| call(&server, 1, tool, args);

        let added = answer("tasqx_note", json!({ "action": "add", "body": body }));
        let added = json_of(&added);
        assert!(added.get("body").is_none(), "never shortened: {added}");
        let id = added["short_id"].to_string();
        let whole = recovered(&e, added["response_cut"].as_str().unwrap());
        assert_eq!(whole["body"], body.as_str());
        let doc = ok(&e, "memory.add", json!({ "title": "t", "body": body }))["id"].clone();
        for (read, write, id, method) in [
            ("get_note", "tasqx_note", json!(id), "note.get"),
            ("get_memory", "tasqx_memory", doc, "memory.get"),
        ] {
            let got = answer("tasqx_browse", json!({ "action": read, "id": id }));
            assert!(text_of(&got).len() <= 24_576, "{read}");
            let cut = json_of(&got);
            assert_eq!(cut["body_truncated"], true, "{read}");
            assert_eq!(cut["body_bytes"], body.len(), "{read}");
            let sent = cut["body"].as_str().unwrap();
            assert!(
                body.starts_with(sent) && sent.len() > 5_000,
                "{read}: a prefix"
            );
            let update = json!({ "action": "update", "id": id, "body": sent });
            let refused = answer(write, update);
            assert!(is_error(&refused), "{write}: {refused}");
            let held = ok(&e, method, json!({ "id": id }));
            assert_eq!(held["body"], body.as_str(), "{write} lost the tail");

            let text = text_of(&refused);
            let (_, cap) = text.split_once("max_body_bytes = ").expect(&text);
            let cap: u64 = cap.split(')').next().unwrap().parse().expect(cap);
            let args = json!({ "action": read, "id": id, "max_body_bytes": cap });
            let got = json_of(&answer("tasqx_browse", args));
            assert_eq!(got["body"], body.as_str(), "{read} with the named cap");
        }
    }
}

/// A task with one annotation per body, and the ids.
fn annotated(e: &Engine, bodies: &[&str]) -> Vec<Value> {
    ok(e, "task.add", json!({ "title": "one" }));
    let add = |body: &&str| {
        let noted = ok(e, "annotation.add", json!({ "ref": 1, "body": body }));
        noted["annotation"]["id"].clone()
    };
    bodies.iter().map(add).collect()
}

fn update_annotation(e: &Engine, id: &Value, body: &str, extra: Value) -> Value {
    let mut args = json!({ "ref": "1", "annotation_id": id, "body": body });
    for (key, value) in extra.as_object().unwrap() {
        args[key] = value.clone();
    }
    let server = McpServer::new(e, Scope::Write);
    // Only the roster tool has an action; the earlier one takes a position.
    let tool = match args.get("action") {
        Some(_) => "tasqx_annotate_task",
        None => "tasqx_update_annotation",
    };
    call(&server, 1, tool, args)
}

/// The caller chooses the cap of a read, so no size tells a cut one from an
/// edit: the start of any stored body is refused, and `replace_body: true`
/// says it is meant.
#[test]
fn the_start_of_a_short_body_is_refused_unless_it_is_said_to_replace() {
    let e = engine();
    let body = "keep every word. ".repeat(65);
    let server = McpServer::new(&e, Scope::Write);
    let task = annotated(&e, &[&body])[0].clone();
    let note = ok(&e, "note.add", json!({ "body": body }))["id"].clone();
    let doc = ok(&e, "memory.add", json!({ "title": "t", "body": body }))["id"].clone();
    let view = json!({ "ref": "1", "max_body_bytes": 128 });
    let view = text_of(&call(&server, 1, "tasqx_get_task", view));
    let cut = &body[..128];
    assert!(view.contains(cut) && !view.contains(&body), "{view}");

    let stored = || {
        [
            ok(&e, "task.get", json!({ "ref": 1 }))["annotations"][0]["body"].clone(),
            ok(&e, "note.get", json!({ "id": note }))["body"].clone(),
            ok(&e, "memory.get", json!({ "id": doc }))["body"].clone(),
        ]
    };
    let update = json!({ "action": "update", "body": cut });
    let of = |tool: &'static str, key: &str, id: &Value| {
        let mut args = update.clone();
        args[key] = id.clone();
        (tool, args)
    };
    let mut writes = [
        of("tasqx_annotate_task", "annotation_id", &task),
        of("tasqx_note", "id", &note),
        of("tasqx_memory", "id", &doc),
    ];
    writes[0].1["ref"] = json!("1");
    for (at, (tool, args)) in writes.iter().enumerate() {
        let refused = call(&server, 1, tool, args.clone());
        let error = &refused["result"]["structuredContent"]["error"];
        assert_eq!(error["code"], "conflict", "{tool}: {refused}");
        assert!(text_of(&refused).contains("replace_body: true"), "{tool}");
        assert_eq!(stored()[at], body.as_str(), "{tool} lost the tail");
        let mut meant = args.clone();
        meant["replace_body"] = json!(true);
        let out = call(&server, 1, tool, meant);
        assert!(!is_error(&out), "{tool}: {out}");
        assert_eq!(stored()[at], cut, "{tool}");
    }
}

/// The refusal names the page of the annotation as well as the cap: a default
/// read shows only the newest ones.
#[test]
fn the_refusal_names_the_page_of_an_old_annotation() {
    let e = engine();
    let old = "o".repeat(20_000);
    let mut bodies = vec!["before", old.as_str()];
    bodies.extend(["later"; 12]);
    let ids = annotated(&e, &bodies);
    let id = ids[1].as_str().unwrap();
    let short = json!(id[..id.len() - 1]);
    let update = json!({ "action": "update" });
    let mut refusals = vec![
        update_annotation(&e, &ids[1], &old[..128], update.clone()),
        update_annotation(&e, &short, &old[..128], update),
        update_annotation(&e, &json!("2"), &old[..128], json!({})),
        update_annotation(&e, &json!(2), &old[..128], json!({})),
    ];
    let refused = text_of(&refusals.remove(0));
    for other in refusals {
        assert_eq!(text_of(&other), refused);
    }
    let named = |key: &str| -> u64 {
        let (_, rest) = refused.split_once(&format!("{key} = ")).expect(&refused);
        let digits = rest.split(|c: char| !c.is_ascii_digit()).next().unwrap();
        digits.parse().unwrap()
    };
    let args = json!({
        "ref": "1",
        "annotations_offset": named("annotations_offset"),
        "annotations_limit": named("annotations_limit"),
        "max_body_bytes": named("max_body_bytes"),
    });
    let server = McpServer::new(&e, Scope::Read);
    let view = text_of(&call(&server, 1, "tasqx_get_task", args));
    assert!(view.contains(&old), "{refused}");
    let task = ok(&e, "task.get", json!({ "ref": 1 }));
    assert_eq!(task["annotations"][1]["body"], old.as_str());
}

/// An edit is not the start of what it replaces: longer, equal and reworded
/// bodies are stored without a word.
#[test]
fn an_edited_annotation_or_note_needs_no_flag() {
    let e = engine();
    let ids = annotated(&e, &["a note with a tail"]);
    let server = McpServer::new(&e, Scope::Write);
    let note = ok(&e, "note.add", json!({ "body": "a note with a tail" }))["id"].clone();
    for body in ["a note with a tail", "a note with a tail, and more", "note"] {
        let out = update_annotation(&e, &ids[0], body, json!({ "action": "update" }));
        assert!(!is_error(&out), "{out}");
        let args = json!({ "action": "update", "id": note, "body": body });
        let out = call(&server, 1, "tasqx_note", args);
        assert!(!is_error(&out), "{out}");
    }
}

/// D322: a note removed through `tasqx_remove` at the `_rev` it was read with,
/// also when that read was cut, goes only while nobody has edited it since.
#[test]
fn a_note_edited_since_it_was_read_is_not_removed() {
    let e = engine();
    let body = ESCAPED.repeat(5_000);
    let id = ok(&e, "note.add", json!({ "body": body }))["id"].clone();
    let server = McpServer::new(&e, Scope::Write);
    let read = || {
        let args = json!({ "action": "get_note", "id": id });
        json_of(&call(&server, 1, "tasqx_browse", args))
    };
    let remove = |rev: &Value| {
        let args = json!({ "object": "note", "id": id, "expected_rev": rev });
        call(&server, 2, "tasqx_remove", args)
    };
    let seen = read();
    assert_eq!(seen["body_truncated"], true);
    ok(&e, "note.update", json!({ "id": id, "body": "edited" }));
    let refused = remove(&seen["_rev"]);
    assert!(is_error(&refused), "{refused}");
    assert!(text_of(&refused).contains("conflict"), "{refused}");
    assert_eq!(read()["body"], "edited");
    let gone = remove(&read()["_rev"]);
    assert_eq!(json_of(&gone)["removed"], true, "{gone}");
}
