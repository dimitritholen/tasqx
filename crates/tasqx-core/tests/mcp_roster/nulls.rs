//! Nulls sent as padding (D325) and the empty string: which clear a field, and
//! which are read as a key left out.

use crate::common::{engine, is_error, mcp_call as call, ok, pin_clock};
use crate::parity::{ann, doc, events, last_check, normalize, note, seed};
use crate::{common, json_of, listed, text_of, PIN};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// D292: `project` is typed `string`, so the schema's own clear is "".
#[test]
fn an_empty_project_clears_a_doc_s_project() {
    let e = engine();
    ok(&e, "project.create", json!({ "name": "p" }));
    let id = ok(
        &e,
        "memory.add",
        json!({ "title": "t", "body": "b", "project": "p" }),
    )["id"]
        .clone();
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_memory",
        json!({ "action": "update", "id": id, "project": "" }),
    );
    assert!(!is_error(&got), "{got}");
    assert_eq!(
        ok(&e, "memory.get", json!({ "id": id }))["project"],
        Value::Null
    );
}

/// `project: ""` clears a doc's project on the new `tasqx_memory` update
/// only; the earlier `tasqx_update_memory` refuses it, as it always did.
#[test]
fn only_the_new_update_reads_an_empty_project_as_a_clear() {
    let e = engine();
    let id = ok(
        &e,
        "memory.add",
        json!({ "title": "T", "body": "b", "project": "p" }),
    )["id"]
        .clone();
    let server = McpServer::new(&e, Scope::Write);
    let old = call(
        &server,
        1,
        "tasqx_update_memory",
        json!({ "id": id, "project": "" }),
    );
    assert!(is_error(&old), "{old}");
    let doc = ok(&e, "memory.get", json!({ "id": id }));
    assert_eq!(doc["project"], "p", "{doc}");
}

/// `args` as a host sends them that converted the schemas for OpenAI strict
/// mode (every key required, optional ones nullable): every property the tool
/// lists is present, the unused ones as `null`, inside a nested object too.
fn null_filled(server: &McpServer, tool: &str, args: &Value) -> Value {
    fn fill(schema: &Value, given: &Value) -> Value {
        let mut out = serde_json::Map::new();
        for (key, prop) in schema["properties"].as_object().unwrap() {
            let sent = match given.get(key) {
                Some(v) if v.is_object() && prop["properties"].is_object() => fill(prop, v),
                Some(v) => v.clone(),
                None => Value::Null,
            };
            out.insert(key.clone(), sent);
        }
        Value::Object(out)
    }
    let tool = listed(server)
        .into_iter()
        .find(|t| t["name"] == tool)
        .unwrap();
    fill(&tool["inputSchema"], args)
}

/// Such a host sends `null` for each property a call does not use. On a tool that joins several
/// actions most properties belong to another action, and all of those nulls
/// were refused as unknown keys. Every action is run beside the same call
/// with the keys left out, and the two must answer and write the same.
#[test]
fn a_null_for_every_unused_property_answers_as_leaving_it_out() {
    pin_clock(PIN);
    let (a, b) = (engine(), engine());
    seed(&a);
    seed(&b);
    let (sa, sb) = (
        McpServer::new(&a, Scope::Write),
        McpServer::new(&b, Scope::Write),
    );
    type Args = fn(&Engine) -> Value;
    let steps: Vec<(&str, Args)> = vec![
        ("tasqx_next", |_| json!({})),
        ("tasqx_list_tasks", |_| json!({})),
        ("tasqx_get_task", |_| json!({ "ref": "1" })),
        ("tasqx_get_task", |_| json!({ "ref": "1", "brief": true })),
        ("tasqx_search_memory", |_| json!({ "query": "ruling" })),
        (
            "tasqx_report",
            |_| json!({ "action": "summary", "group_by": "status" }),
        ),
        ("tasqx_report", |_| json!({ "action": "outcomes" })),
        ("tasqx_browse", |_| json!({ "action": "list_memory" })),
        (
            "tasqx_browse",
            |e| json!({ "action": "get_memory", "id": doc(e) }),
        ),
        ("tasqx_browse", |_| json!({ "action": "list_notes" })),
        (
            "tasqx_browse",
            |e| json!({ "action": "get_note", "id": note(e) }),
        ),
        ("tasqx_browse", |_| json!({ "action": "list_projects" })),
        (
            "tasqx_add_task",
            |_| json!({ "title": "strict", "set": { "estimate": "1h" } }),
        ),
        ("tasqx_start_task", |_| json!({ "ref": "2" })),
        ("tasqx_work", |_| json!({ "action": "claim", "ref": "2" })),
        ("tasqx_work", |_| json!({ "action": "release", "ref": "2" })),
        ("tasqx_work", |_| json!({ "action": "stop", "ref": "2" })),
        (
            "tasqx_work",
            |_| json!({ "action": "adjust_tracked", "ref": "2", "delta": "+5m", "reason": "r" }),
        ),
        (
            "tasqx_work",
            |_| json!({ "action": "add_tokens", "ref": "2", "tokens": { "total_tokens": 5, "tool": "t" } }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "set", "ref": "3", "set": { "due": "2027-01-01T00:00:00Z", "priority": "H" } }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "set", "ref": "3", "set": { "priority": "L" } }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "tag", "ref": "3", "tags": ["x"] }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "add_check", "ref": "3", "body": "c3" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "set_check", "ref": "3", "check": "1", "state": "passed" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "depend", "ref": "3", "depends_on": "4" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "cancel", "ref": "4" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "reopen", "ref": "4" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "accept", "ref": "5" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "decline", "ref": "6" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "duplicate", "ref": "7", "of": "1" }),
        ),
        (
            "tasqx_annotate_task",
            |_| json!({ "ref": "1", "body": "second" }),
        ),
        (
            "tasqx_annotate_task",
            |e| json!({ "action": "update", "ref": "1", "annotation_id": ann(e), "body": "2nd" }),
        ),
        (
            "tasqx_annotate_task",
            |e| json!({ "action": "move", "ref": "1", "annotation_id": ann(e), "to": "2" }),
        ),
        (
            "tasqx_memory",
            |_| json!({ "action": "add", "title": "T", "body": "b", "project": "p" }),
        ),
        (
            "tasqx_memory",
            |e| json!({ "action": "update", "id": doc(e), "title": "T2" }),
        ),
        ("tasqx_note", |_| json!({ "action": "add", "body": "n" })),
        (
            "tasqx_note",
            |e| json!({ "action": "update", "id": note(e), "body": "n longer" }),
        ),
        (
            "tasqx_note",
            |e| json!({ "action": "promote", "id": note(e), "to": "task" }),
        ),
        ("tasqx_project", |_| json!({ "name": "q" })),
        (
            "tasqx_remove",
            |e| json!({ "object": "annotation", "ref": "2", "id": ann(e) }),
        ),
        (
            "tasqx_remove",
            |e| json!({ "object": "check", "ref": "1", "id": last_check(e) }),
        ),
        (
            "tasqx_remove",
            |_| json!({ "object": "dependency", "ref": "3", "id": "4" }),
        ),
        (
            "tasqx_remove",
            |_| json!({ "object": "tag", "ref": "3", "tags": ["x"] }),
        ),
        (
            "tasqx_remove",
            |e| json!({ "object": "note", "id": note(e) }),
        ),
        (
            "tasqx_remove",
            |e| json!({ "object": "memory", "id": doc(e) }),
        ),
        ("tasqx_complete_task", |_| json!({ "ref": "1" })),
    ];
    let mut faults = Vec::new();
    let mut run = std::collections::BTreeSet::new();
    for (i, (tool, args)) in steps.iter().enumerate() {
        let (plain, given) = (args(&a), args(&b));
        let action = ["action", "object", "brief"]
            .iter()
            .find_map(|k| plain.get(*k).map(ToString::to_string))
            .unwrap_or_default();
        run.insert((tool.to_string(), action.clone()));
        let left_out = call(&sa, i as i64, tool, plain);
        let filled = call(&sb, i as i64, tool, null_filled(&sb, tool, &given));
        assert!(!is_error(&left_out), "{tool} {action}: {left_out}");
        let mut got = normalize(&text_of(&filled));
        // The one thing a padded edit adds: what its nulls did not clear.
        if let Ok(Value::Object(mut out)) = serde_json::from_str::<Value>(&got) {
            if out.remove("nulls_hint").is_some() {
                got = Value::Object(out).to_string();
            }
        }
        if normalize(&text_of(&left_out)) != got {
            faults.push(format!("{tool} {action}: {}", text_of(&filled)));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    assert_eq!(events(&a), events(&b));

    // Every action the roster lists was run above.
    for t in listed(&sa) {
        let name = t["name"].as_str().unwrap();
        for key in ["action", "object"] {
            let props = &t["inputSchema"]["properties"];
            for act in props[key]["enum"].as_array().into_iter().flatten() {
                let defaulted = props[key]["description"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("default {}", act.as_str().unwrap()));
                assert!(
                    defaulted || run.contains(&(name.to_string(), act.to_string())),
                    "{name} {act} was not run"
                );
            }
        }
    }
}

/// The other half of the rule: a `null` in a sparse `set` still clears. A `null` under a key the tool never listed is still a typo.
#[test]
fn a_null_still_clears_and_an_unlisted_null_is_still_refused() {
    let e = engine();
    let id = common::add(&e, "dated");
    let due = || {
        ok(
            &e,
            "task.modify",
            json!({ "ref": id, "set": { "due": "2027-01-01T00:00:00Z" } }),
        );
    };
    let server = McpServer::new(&e, Scope::Write);
    due();
    let got = call(
        &server,
        1,
        "tasqx_modify_task",
        json!({ "ref": id, "set": { "due": null } }),
    );
    assert!(!is_error(&got), "{got}");
    assert!(ok(&e, "task.get", json!({ "ref": id }))["due"].is_null());

    due();
    let filled = null_filled(
        &server,
        "tasqx_modify_task",
        &json!({ "action": "set", "ref": id.to_string(), "set": {}, "clear": ["due"] }),
    );
    let got = call(&server, 2, "tasqx_modify_task", filled);
    assert!(!is_error(&got), "{got}");
    assert!(ok(&e, "task.get", json!({ "ref": id }))["due"].is_null());

    let typo = call(
        &server,
        4,
        "tasqx_browse",
        json!({ "action": "list_notes", "projct": null }),
    );
    assert!(is_error(&typo), "{typo}");
}

/// A host that pads only some unused keys must not clear a doc's project
/// either: on `tasqx_memory` `update` a `null` project is never sent on, and
/// `""` is the clear. The earlier tool and the JSON API keep `null` as theirs.
#[test]
fn a_null_project_never_clears_a_doc_on_the_new_update() {
    let e = engine();
    let id = ok(
        &e,
        "memory.add",
        json!({ "title": "t", "body": "b", "project": "p" }),
    )["id"]
        .clone();
    let project = || ok(&e, "memory.get", json!({ "id": id }))["project"].clone();
    let server = McpServer::new(&e, Scope::Write);
    for args in [
        json!({ "action": "update", "id": id, "title": "t1", "project": null }),
        json!({ "action": "update", "id": id, "title": "t2", "project": null, "standing": null }),
    ] {
        let got = call(&server, 1, "tasqx_memory", args);
        assert!(!is_error(&got), "{got}");
        assert_eq!(project(), "p");
    }
    // Nothing else named: refused, not a silent success.
    let alone = json!({ "action": "update", "id": id, "project": null });
    let got = call(&server, 2, "tasqx_memory", alone);
    assert!(is_error(&got), "{got}");
    assert_eq!(project(), "p");

    let old = json!({ "id": id, "project": null });
    let got = call(&server, 3, "tasqx_update_memory", old);
    assert!(!is_error(&got), "{got}");
    assert!(project().is_null());
}

/// A `set` that names every field reads its nulls as padding, so the answer
/// names the ones that hold a value and were kept, and points to `clear`. A
/// caller who meant to clear them can see it did not happen.
#[test]
fn a_padded_set_names_the_fields_its_nulls_did_not_clear() {
    let e = engine();
    let id = common::add_with(
        &e,
        "dated",
        json!({ "due": "2027-01-01T00:00:00Z", "estimate": "1h" }),
    );
    let server = McpServer::new(&e, Scope::Write);
    let padded = |args: Value| {
        let got = call(
            &server,
            1,
            "tasqx_modify_task",
            null_filled(&server, "tasqx_modify_task", &args),
        );
        assert!(!is_error(&got), "{got}");
        json_of(&got)
    };
    let r = id.to_string();
    let out = padded(json!({ "action": "set", "ref": r, "set": { "title": "new" } }));
    let hint = out["nulls_hint"].as_str().expect("a hint");
    for named in ["`due`", "`estimate`", "`clear`"] {
        assert!(hint.contains(named), "{hint}");
    }
    // Nothing is said about a field that holds nothing, or cannot be cleared.
    for unnamed in ["`wait`", "`tracked`", "`priority`", "`status`", "`title`"] {
        assert!(!hint.contains(unnamed), "{hint}");
    }
    assert!(!ok(&e, "task.get", json!({ "ref": id }))["due"].is_null());

    let out = padded(
        json!({ "action": "set", "ref": r, "set": { "title": "n2" }, "clear": ["due", "estimate"] }),
    );
    assert!(out.get("nulls_hint").is_none(), "{out}");
    assert!(ok(&e, "task.get", json!({ "ref": id }))["due"].is_null());

    // A sparse edit is not padded and gets no hint.
    let sparse = call(
        &server,
        2,
        "tasqx_modify_task",
        json!({ "ref": id, "set": { "due": null, "priority": "H" } }),
    );
    assert!(json_of(&sparse).get("nulls_hint").is_none(), "{sparse}");
}
