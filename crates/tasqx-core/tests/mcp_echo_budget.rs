//! Task #177: what a write echoes and what a refusal quotes stay inside the
//! response budget, and every field left out can be read back (D332).

mod common;

use common::{all_recovered, engine, is_error, json_of, mcp_call as call, ok, recovered, text_of};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// The answer of `tool`, checked against the budget, which counts its decoded
/// text blocks.
fn answer(e: &Engine, tool: &str, args: Value) -> Value {
    let got = call(&McpServer::new(e, Scope::Write), 1, tool, args);
    let size = text_of(&got).len();
    assert!(size <= 24_576, "{tool} answered {size} B");
    got
}

#[test]
fn a_huge_project_name_is_left_out_of_the_echo_and_read_back() {
    let e = engine();
    let name = format!("x{}", "é".repeat(13_000));
    let got = answer(&e, "tasqx_project", json!({ "name": name }));
    assert_eq!(got["result"]["isError"], false, "{got}");
    let note = json_of(&got)["response_cut"].as_str().unwrap().to_string();
    assert!(note.contains("succeeded"), "{note}");
    assert!(note.contains("`name` (26001 bytes)"), "{note}");
    assert_eq!(recovered(&e, &note)["projects"][0]["name"], name.as_str());
}

#[test]
fn a_refusal_that_quotes_a_huge_argument_keeps_its_start_and_its_end() {
    let e = engine();
    ok(&e, "task.add", json!({ "title": "one" }));
    let args = json!({ "ref": "1", "action": "😺".repeat(6_500) });
    let got = answer(&e, "tasqx_modify_task", args);
    assert!(is_error(&got), "{got}");
    let error = &got["result"]["structuredContent"]["error"];
    assert_eq!(error["code"], "bad_request");
    for text in [text_of(&got).as_str(), error["message"].as_str().unwrap()] {
        assert!(text.contains("bytes left out"), "{text}");
        assert!(text.contains("set_check"), "the accepted actions: {text}");
    }
    let long = "w".repeat(30_000);
    for (tool, args) in [
        ("tasqx_get_task", json!({ "ref": long })),
        ("tasqx_add_task", json!({ (long.clone()): 1 })),
    ] {
        assert!(is_error(&answer(&e, tool, args)), "{tool}");
    }
}

/// A protocol error quotes the name it does not know.
#[test]
fn a_protocol_error_that_quotes_a_huge_name_stays_small() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write);
    let long = "w".repeat(30_000);
    for msg in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": long } }),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "prompts/get", "params": { "name": long } }),
        json!({ "jsonrpc": "2.0", "id": 1, "method": long }),
    ] {
        let got = server.handle_message(&msg).unwrap();
        assert!(got["error"]["code"].is_i64(), "{got}");
        assert!(got.to_string().len() < 3_000, "{}", got.to_string().len());
    }
}

#[test]
fn a_task_with_a_huge_title_stays_in_the_budget_from_add_to_done() {
    let e = engine();
    let long = "w".repeat(30_000);
    answer(&e, "tasqx_add_task", json!({ "title": long }));
    let got = answer(&e, "tasqx_next", json!({}));
    assert!(
        is_error(&got),
        "a cut view would hide what is missing: {got}"
    );
    let next = recovered(&e, &text_of(&got));
    assert_eq!(next["task"]["title"], long.as_str());
    answer(&e, "tasqx_next", json!({ "include_json": true }));
    let listed = answer(&e, "tasqx_list_tasks", json!({ "filter": long }));
    assert!(is_error(&listed), "{listed}");
    answer(&e, "tasqx_start_task", json!({ "ref": "1" }));
    let done = json!({ "ref": "1", "view": "card" });
    answer(&e, "tasqx_complete_task", done);
}

/// Nothing is kept free for a hint that does not follow: an echo that fits is
/// whole, to the last byte.
#[test]
fn an_echo_that_fits_the_budget_is_never_cut() {
    let size = |title: &str| {
        let got = answer(&engine(), "tasqx_add_task", json!({ "title": title }));
        (text_of(&got).len(), json_of(&got))
    };
    let (one, _) = size("t");
    let title = "t".repeat(24_576 - one + 1);
    let (bytes, whole) = size(&title);
    assert_eq!(bytes, 24_576);
    assert_eq!(whole["title"], title.as_str());
    let (_, cut) = size(&format!("{title}t"));
    assert!(cut.get("title").is_none() && cut["response_cut"].is_string());
}

/// The hint of D325 is counted with the echo it belongs to, and is not what is
/// left out when the two do not fit together.
#[test]
fn a_nulls_hint_is_fitted_with_its_echo() {
    let e = engine();
    let due = json!({ "title": "t", "due": "2027-01-01T00:00:00Z" });
    ok(&e, "task.add", due);
    let server = McpServer::new(&e, Scope::Write);
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let tools = server.handle_message(&list).unwrap()["result"]["tools"].clone();
    let tool = |t: &&Value| t["name"] == "tasqx_modify_task";
    let modify = tools.as_array().unwrap().iter().find(tool).unwrap();
    let mut set = json!({});
    let fields = &modify["inputSchema"]["properties"]["set"]["properties"];
    for field in fields.as_object().expect("the fields of `set`").keys() {
        set[field] = Value::Null;
    }
    set["title"] = json!("t".repeat(24_450));
    let args = json!({ "ref": "1", "action": "set", "set": set });
    let out = json_of(&answer(&e, "tasqx_modify_task", args));
    let hint = out["nulls_hint"].as_str().expect("the hint");
    assert!(hint.contains("`due`"), "{hint}");
    assert!(out["response_cut"].is_string(), "{out}");
}

/// D332: an echo that leaves a list out names it, how many entries it held and
/// a call that returns them, and a task too large to read says that a check
/// failed. Nothing is shortened to a list that looks whole.
#[test]
fn a_list_left_out_of_an_echo_is_named_with_a_call_that_returns_it() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write);
    let checks: Vec<String> = (0..2_000).map(|i| format!("criterion {i}")).collect();
    let args = json!({ "title": "many", "checks": checks });
    let out = json_of(&call(&server, 1, "tasqx_add_task", args));
    assert_eq!(out["short_id"], 1, "{out}");
    assert!(out.get("checks").is_none(), "{out}");
    let note = out["response_cut"].as_str().unwrap();
    assert!(note.contains("`checks` (2000 entries)"), "{note}");
    let held = recovered(&e, note)["checks"].clone();
    assert_eq!(held.as_array().unwrap().len(), 2_000);

    let last = json!({ "ref": 1, "check_id": held[1_999]["id"], "state": "failed" });
    ok(&e, "check.set", last);
    for brief in [false, true] {
        let args = json!({ "ref": "1", "brief": brief });
        let got = call(&server, 1, "tasqx_get_task", args);
        assert!(is_error(&got), "{got}");
        let text = text_of(&got);
        assert!(text.contains("2000 checks, 1 of them failed"), "{text}");
        assert_eq!(recovered(&e, &text)["checks"][1_999]["state"], "failed");
    }
    let done = json_of(&call(
        &server,
        1,
        "tasqx_complete_task",
        json!({ "ref": "1" }),
    ));
    if let Some(note) = done["response_cut"].as_str() {
        assert!(note.contains("1 of them failed"), "{note}");
    }
}

/// A move writes to one task and takes from another: both are named by id,
/// each with the call that reads it.
#[test]
fn a_moved_annotation_left_out_names_both_tasks() {
    let e = engine();
    for title in ["from", "to"] {
        ok(&e, "task.add", json!({ "title": title }));
    }
    let body = "long ".repeat(6_000);
    let noted = ok(&e, "annotation.add", json!({ "ref": 1, "body": body }));
    let id = noted["annotation"]["id"].clone();
    let args = json!({ "action": "move", "ref": "1", "annotation_id": id, "to": "2" });
    let out = json_of(&answer(&e, "tasqx_annotate_task", args));
    assert_eq!(out["annotation"]["id"], id, "{out}");
    let note = out["response_cut"].as_str().unwrap();
    let read = all_recovered(&e, note);
    assert_eq!(read.len(), 2, "{note}");
    assert_eq!(read[0]["short_id"], 2, "{note}");
    assert_eq!(read[0]["annotations"][0]["id"], id);
    assert_eq!(read[0]["annotations"][0]["body"], body.as_str());
    assert_eq!(read[1]["short_id"], 1, "{note}");
}

/// A promotion writes a task or a doc and archives the note: both are named,
/// and no call holds a null.
#[test]
fn a_promoted_note_left_out_names_what_was_filed_and_the_note() {
    for to in ["task", "memory"] {
        let e = engine();
        let body = format!("head\n{}", "long ".repeat(6_000));
        let note = ok(&e, "note.add", json!({ "body": body }));
        let args = json!({ "action": "promote", "id": note["id"], "to": to });
        let got = answer(&e, "tasqx_note", args);
        assert!(!is_error(&got), "{got}");
        let out = json_of(&got);
        let cut = out["response_cut"].as_str().unwrap();
        assert!(!cut.contains("null"), "{cut}");
        let read = all_recovered(&e, cut);
        assert_eq!(read.len(), 2, "{cut}");
        assert_eq!(read[0]["title"], "head", "{cut}");
        assert_eq!(read[1]["id"], note["id"], "{cut}");
        assert_eq!(read[1]["body"], body.as_str());
    }
}

/// `unblocked` is not in any later read, and `blocks`, which is, also names
/// the tasks that still wait: the answer says both.
#[test]
fn unblocked_left_out_of_a_completion_is_counted_and_told_from_blocks() {
    let e = engine();
    ok(&e, "task.add", json!({ "title": "gate" }));
    ok(&e, "task.add", json!({ "title": "other gate" }));
    for _ in 0..1_500 {
        ok(&e, "task.add", json!({ "title": "t" }));
    }
    // Long ids fill the list with few tasks; edges added one by one through
    // the API are each checked for a cycle.
    let edges = "UPDATE tasks SET short_id = short_id + 1000000000000000 WHERE short_id > 2;
        INSERT INTO dependencies (task_id, depends_on_id)
            SELECT t.id, g.id FROM tasks t JOIN tasks g ON g.short_id = 1
            WHERE t.short_id > 2;
        INSERT INTO dependencies (task_id, depends_on_id)
            SELECT t.id, g.id FROM tasks t JOIN tasks g ON g.short_id = 2
            WHERE t.short_id = 1000000000000003;";
    e.conn().execute_batch(edges).expect("edges");
    let args = json!({ "ref": "1", "include_retro": false });
    let out = json_of(&answer(&e, "tasqx_complete_task", args));
    assert!(out.get("unblocked").is_none(), "{out}");
    let note = out["response_cut"].as_str().unwrap();
    assert!(note.contains("1499 tasks can start now"), "{note}");
    assert!(
        note.contains("`blocks`") && note.contains("still wait"),
        "{note}"
    );
    let blocks = recovered(&e, note)["blocks"].clone();
    assert_eq!(blocks.as_array().unwrap().len(), 1_500);
}

/// A notice that names a read must not name one that is refused.
#[test]
fn an_omitted_closing_card_names_a_read_that_answers() {
    let e = engine();
    let checks: Vec<String> = (0..1_300).map(|i| format!("criterion {i}")).collect();
    ok(&e, "task.add", json!({ "title": "many", "checks": checks }));
    let args = json!({ "ref": "1", "view": "card" });
    let got = answer(&e, "tasqx_complete_task", args.clone());
    assert!(!is_error(&got), "{got}");
    let notice = got["result"]["content"][0]["text"].as_str().unwrap();
    assert!(notice.starts_with("Closing card omitted"), "{notice}");
    assert!(is_error(&answer(&e, "tasqx_get_task", args)));
    let task = recovered(&e, notice);
    assert_eq!(task["checks"].as_array().unwrap().len(), 1_300);
}

/// From PR #443: which field makes a project row too large is decided on
/// serialized bytes, the ones the budget counts. 15,000 newlines weigh more
/// than 16,000 letters.
#[test]
fn an_oversized_project_row_blames_the_field_that_serializes_larger() {
    let e = engine();
    let project = json!({ "name": "n".repeat(16_000), "description": "\n".repeat(15_000) });
    ok(&e, "project.create", project);
    let server = McpServer::new(&e, Scope::Read);
    let args = json!({ "action": "list_projects" });
    let got = call(&server, 1, "tasqx_browse", args);
    assert!(is_error(&got), "{got}");
    assert!(
        text_of(&got).contains("its `description`"),
        "{}",
        text_of(&got)
    );
}

/// The call that reads an oversized row whole keeps the arguments that select
/// it: without `include_archived` the row at that offset is another project.
#[test]
fn an_oversized_archived_project_is_read_by_the_call_it_names() {
    let e = engine();
    let big = "z".repeat(25_000);
    for name in ["a", "b", big.as_str()] {
        ok(&e, "project.create", json!({ "name": name }));
        ok(&e, "project.archive", json!({ "name": name }));
    }
    ok(&e, "project.create", json!({ "name": "live" }));
    let mut args = json!({ "action": "list_projects", "include_archived": true });
    let all = ok(&e, "project.list", json!({ "include_archived": true }));
    let rows = all["projects"].as_array().unwrap();
    let at = rows.iter().position(|p| p["name"] == big.as_str()).unwrap();
    args["offset"] = json!(at);
    let got = answer(&e, "tasqx_browse", args);
    assert!(is_error(&got), "{got}");
    let read = recovered(&e, &text_of(&got));
    assert_eq!(read["projects"][0]["name"], big.as_str());
}
