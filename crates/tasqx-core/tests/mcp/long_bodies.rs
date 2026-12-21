//! Note and doc bodies are bounded per response (D241, D305): how the rest is
//! read, and that a cut body is never written back.

use crate::common::{engine, is_error, mcp_call as call};
use crate::session_project::temp_repo;
use crate::tool_list::listed_annotations;
use crate::tool_text;
use serde_json::{json, Value};
use tasqx_core::{McpServer, Scope};

/// D241: `note.list` returns whole bodies, so this transport pages it by
/// default the way it pages `memory.list`, and `total` says what was cut.
#[test]
fn list_notes_is_paged_by_default() {
    let engine = engine();
    for i in 0..25 {
        engine
            .note_add(&json!({ "body": format!("note {i}") }))
            .expect("seed a note");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let page = tool_text(&call(&server, 1, "tasqx_list_notes", json!({})));
    assert_eq!(page["count"], json!(20), "{page}");
    assert_eq!(page["total"], json!(25), "{page}");
    assert_eq!(page["next_offset"], json!(20), "{page}");
}

// ---- D241 addendum: note bodies are bounded per response ---------------------

/// A default `tasqx_list_notes` page of twenty enormous notes fits the
/// response budget because each body is cut and marked, and `tasqx_get_note`
/// is the read that returns one whole: at D148's default cap, then every byte
/// once `max_body_bytes` is raised to the `body_bytes` the cut reported.
#[test]
fn a_page_of_huge_notes_fits_the_budget_and_one_is_read_whole_by_get_note() {
    let engine = engine();
    for i in 0..25 {
        tasqx_core::dispatch(
            &engine,
            "note.add",
            &json!({ "body": format!("note {i} {}", "Read later — https://example.com/a.\n".repeat(3_000)) }),
        )
        .expect("note.add");
    }
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_list_notes", json!({}));
    assert!(!is_error(&out), "{out}");
    let sent = serde_json::to_string(&out).expect("json").len();
    assert!(sent < 24_576, "a default page answered {sent} bytes");
    let page = tool_text(&out);
    assert_eq!(
        page["count"],
        json!(20),
        "the page is not shortened: {page}"
    );
    let full = page["notes"][0]["body_bytes"].as_u64().expect("body_bytes");
    for note in page["notes"].as_array().expect("notes") {
        assert_eq!(note["body_truncated"], json!(true), "{note}");
    }

    let one = tool_text(&call(&server, 2, "tasqx_get_note", json!({ "id": 25 })));
    assert_eq!(one["body_truncated"], json!(true), "D148's default cap");
    assert_eq!(one["body"].as_str().expect("body").len(), 16_384);
    let whole = tool_text(&call(
        &server,
        3,
        "tasqx_get_note",
        json!({ "id": 25, "max_body_bytes": full }),
    ));
    assert!(
        whole.get("body_truncated").is_none(),
        "{}",
        whole["body_bytes"]
    );
    assert_eq!(whole["body"].as_str().expect("body").len() as u64, full);
}

// ---- #22 (D305): a memory doc's body is bounded per response -----------------

/// A body the size of an imported DESIGN.md, in two shapes: plain prose, and
/// prose whose quotes and backslashes double on the wire, so the byte cap
/// alone does not hold the budget and the fit behind it has to.
fn huge_doc_bodies() -> [String; 2] {
    [
        "## A heading — café, naïve\nOrdinary prose that runs on for a while.\n".repeat(16_000),
        "\"\\\"q\"\\\n".repeat(150_000),
    ]
}

/// #22: `tasqx_get_memory` answered a 1.1 MB doc whole. It now cuts the body
/// at D148's default cap, inside the 24 KB budget, marks the cut with the
/// real `body_bytes`, and names the `body_offset` that reads on; walking
/// those offsets returns every byte, multibyte characters included (D305).
#[test]
fn a_one_megabyte_doc_answers_inside_the_budget_and_its_offsets_walk_every_byte() {
    let engine = engine();
    for (n, body) in huge_doc_bodies().into_iter().enumerate() {
        assert!(body.len() > 1_000_000, "{}", body.len());
        let id = engine
            .memory_add(&json!({ "title": format!("big {n}"), "body": body }))
            .expect("memory.add")["id"]
            .clone();
        let server = McpServer::new(&engine, Scope::Read);

        let first = call(
            &server,
            1,
            "tasqx_browse",
            json!({ "action": "get_memory", "id": id }),
        );
        assert!(!is_error(&first), "{first}");
        let sent = first["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .len();
        assert!(
            sent <= 24_576,
            "shape {n}: a default read answered {sent} bytes"
        );
        let doc = tool_text(&first);
        assert_eq!(doc["body_truncated"], json!(true), "shape {n}");
        assert_eq!(doc["body_bytes"], json!(body.len()), "shape {n}");
        assert_eq!(
            doc["title"],
            json!(format!("big {n}")),
            "the doc's fields stay"
        );

        let mut got = doc["body"].as_str().expect("body").to_string();
        let mut next = doc["next_body_offset"].clone();
        let mut id_n = 2;
        while let Some(at) = next.as_u64() {
            assert_eq!(
                at,
                got.len() as u64,
                "shape {n}: the offset is where the cut stopped"
            );
            let part = call(
                &server,
                id_n,
                "tasqx_browse",
                json!({ "action": "get_memory", "id": id, "body_offset": at }),
            );
            let sent = part["result"]["content"][0]["text"]
                .as_str()
                .expect("text")
                .len();
            assert!(
                sent <= 24_576,
                "shape {n}: a walked read answered {sent} bytes"
            );
            let part = tool_text(&part);
            got.push_str(part["body"].as_str().expect("body"));
            next = part["next_body_offset"].clone();
            id_n += 1;
            assert!(id_n < 500, "shape {n}: the walk does not end");
        }
        assert!(got == body, "shape {n}: the walk lost or added bytes");
    }
}

/// D148's escape, one read over: a caller who raises `max_body_bytes` to the
/// `body_bytes` a cut reported reads the doc whole, oversized on purpose.
#[test]
fn a_raised_cap_reads_a_huge_doc_whole() {
    let engine = engine();
    let body = huge_doc_bodies()[0].clone();
    let id = engine
        .memory_add(&json!({ "title": "big", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Read);
    let whole = tool_text(&call(
        &server,
        1,
        "tasqx_get_memory",
        json!({ "id": id, "max_body_bytes": body.len() }),
    ));
    assert!(
        whole.get("body_truncated").is_none(),
        "{}",
        whole["body_bytes"]
    );
    assert!(whole["body"] == json!(body));
    assert!(whole.get("next_body_offset").is_none());
}

/// D305, review round 1: a prefix check misses a doc's final slice and an
/// edited first slice, and either written back drops the rest of the doc.
/// So a body shorter than the stored one, for a doc a default read cuts, is
/// refused unless the caller says `replace_body: true`; a short doc that a
/// default read answers whole still takes a shorter edit as before.
#[test]
fn a_shorter_body_for_a_doc_a_default_read_cuts_needs_replace_body() {
    let engine = engine();
    let body = "keep every word of this doc. ".repeat(600);
    assert!(body.len() > 16_384);
    let id = engine
        .memory_add(&json!({ "title": "keep", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    let first = tool_text(&call(&server, 1, "tasqx_get_memory", json!({ "id": id })));
    let next = first["next_body_offset"].clone();
    let last = tool_text(&call(
        &server,
        2,
        "tasqx_get_memory",
        json!({ "id": id, "body_offset": next }),
    ));
    let mut edited = first["body"].as_str().expect("body").to_string();
    edited.replace_range(0..1, "K");
    for (n, sent) in [last["body"].clone(), json!(edited)]
        .into_iter()
        .enumerate()
    {
        let out = call(
            &server,
            10 + n as i64,
            "tasqx_update_memory",
            json!({ "id": id, "body": sent }),
        );
        assert!(is_error(&out), "case {n}: {out}");
        assert_eq!(
            out["result"]["structuredContent"]["error"]["code"],
            json!("conflict"),
            "case {n}"
        );
        let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
        assert!(held["body"] == json!(body), "case {n}: the doc is intact");
    }

    let out = call(
        &server,
        20,
        "tasqx_memory",
        json!({ "action": "update", "id": id, "body": "short now", "replace_body": true }),
    );
    assert!(!is_error(&out), "{out}");
    let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert_eq!(held["body"], json!("short now"));

    let small = engine
        .memory_add(&json!({ "title": "small", "body": "a b c d" }))
        .expect("memory.add")["id"]
        .clone();
    let out = call(
        &server,
        21,
        "tasqx_update_memory",
        json!({ "id": small, "body": "a b" }),
    );
    assert!(
        is_error(&out),
        "round 3: any shorter body needs replace_body: {out}"
    );
    let out = call(
        &server,
        22,
        "tasqx_update_memory",
        json!({ "id": small, "body": "a b", "replace_body": true }),
    );
    assert!(!is_error(&out), "{out}");
}

/// D305, round 3: on MCP any body shorter than the stored doc's is refused
/// without `replace_body: true`, however the doc was read. A short doc read
/// with an explicit `max_body_bytes: 5`, then with a `body_offset`, and
/// written back is refused, through `name` (one test per entry name).
fn a_sliced_short_doc_written_back_is_refused_through(name: &str, extra: Value) {
    let engine = engine();
    let body = "first second third fourth fifth sixth";
    let id = engine
        .memory_add(&json!({ "title": "short", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    for (n, read) in [json!({ "max_body_bytes": 5 }), json!({ "body_offset": 6 })]
        .into_iter()
        .enumerate()
    {
        let mut args = read.clone();
        args["id"] = id.clone();
        let slice = tool_text(&call(&server, 1, "tasqx_get_memory", args));
        let mut write = extra.clone();
        write["id"] = id.clone();
        write["body"] = slice["body"].clone();
        let out = call(&server, 2, name, write);
        assert!(is_error(&out), "{name} read {n}: {out}");
        let err = &out["result"]["structuredContent"]["error"];
        assert_eq!(err["code"], json!("conflict"), "{name} read {n}");
        let msg = err["message"].as_str().expect("message");
        assert!(
            msg.contains("replace_body") && msg.contains("slice"),
            "{msg}"
        );
        let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
        assert_eq!(
            held["body"],
            json!(body),
            "{name} read {n}: the doc is intact"
        );
    }
    let mut write = extra;
    write["id"] = id.clone();
    write["body"] = json!("first");
    write["replace_body"] = json!(true);
    let out = call(&server, 3, name, write);
    assert!(!is_error(&out), "{out}");
}

#[test]
fn a_sliced_short_doc_written_back_is_refused_through_tasqx_update_memory() {
    a_sliced_short_doc_written_back_is_refused_through("tasqx_update_memory", json!({}));
}

#[test]
fn a_sliced_short_doc_written_back_is_refused_through_tasqx_memory_update() {
    a_sliced_short_doc_written_back_is_refused_through(
        "tasqx_memory",
        json!({ "action": "update" }),
    );
}

/// D305, round 3: a default read the session's own `stale_refs` pushed over
/// the budget is cut, and that cut written back is refused like any other
/// shorter body.
#[test]
fn a_default_cut_caused_by_stale_refs_written_back_is_refused() {
    let engine = engine();
    let repo = temp_repo("stale-cut/stalecut");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    engine
        .project_create(&json!({ "name": "stalecut" }))
        .unwrap();
    let body: String = (0..20)
        .map(|i| format!("see `src/{}{i}.rs` and ", "n".repeat(600)))
        .collect();
    assert!(body.len() < 16_384, "{}", body.len());
    let id = engine
        .memory_add(&json!({ "title": "stale", "body": body, "project": "stalecut" }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(repo));
    let read = tool_text(&call(&server, 1, "tasqx_get_memory", json!({ "id": id })));
    assert_eq!(
        read["body_truncated"],
        json!(true),
        "stale_refs made the read cut"
    );
    let out = call(
        &server,
        2,
        "tasqx_update_memory",
        json!({ "id": id, "body": read["body"] }),
    );
    assert!(is_error(&out), "{out}");
    let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert!(held["body"] == json!(body), "the doc is intact");
}

/// D305, review round 1: the fit measures what it sends. A body whose first
/// part escapes six-fold and whose rest is plain fooled an estimate from the
/// average ratio; the answer must still fit, and the walk must still be whole.
#[test]
fn a_mixed_escape_doc_fits_the_budget_by_its_real_size() {
    let engine = engine();
    let body = format!("{}{}", "\u{1}".repeat(3_000), "a".repeat(200_000));
    let id = engine
        .memory_add(&json!({ "title": "mixed", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Read);
    let mut got = String::new();
    let mut next = json!(0);
    let mut n = 1;
    while let Some(at) = next.as_u64() {
        let out = call(
            &server,
            n,
            "tasqx_get_memory",
            json!({ "id": id, "body_offset": at }),
        );
        let sent = out["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .len();
        assert!(sent <= 24_576, "read {n} answered {sent} bytes");
        let part = tool_text(&out);
        got.push_str(part["body"].as_str().expect("body"));
        next = part["next_body_offset"].clone();
        n += 1;
        assert!(n < 100, "the walk does not end");
    }
    assert!(got == body, "the walk lost or added bytes");
}

/// D305, review round 1: a doc whose own fields are over the budget has no
/// slice that fits, so the read is refused with `response_too_large` rather
/// than sent oversized.
#[test]
fn a_doc_whose_title_alone_is_over_the_budget_is_refused() {
    let engine = engine();
    let id = engine
        .memory_add(&json!({ "title": "t".repeat(25_000), "body": "body" }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Read);
    let out = call(&server, 1, "tasqx_get_memory", json!({ "id": id }));
    assert!(is_error(&out), "{out}");
    assert_eq!(
        out["result"]["structuredContent"]["error"]["code"],
        json!("response_too_large")
    );
}

/// A cut doc written back would destroy its tail: `tasqx_update_memory`
/// refuses a body that is a strict prefix of the stored one, as
/// `tasqx_update_note` does (D241 addendum, D305).
#[test]
fn a_cut_doc_body_written_back_is_refused() {
    let engine = engine();
    let body = "keep every word of this doc. ".repeat(1_000);
    let id = engine
        .memory_add(&json!({ "title": "keep", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    let cut = tool_text(&call(&server, 1, "tasqx_get_memory", json!({ "id": id })));
    assert_eq!(cut["body_truncated"], json!(true), "{cut}");
    let out = call(
        &server,
        2,
        "tasqx_update_memory",
        json!({ "id": id, "body": cut["body"] }),
    );
    assert!(is_error(&out), "{out}");
    assert_eq!(
        out["result"]["structuredContent"]["error"]["code"],
        json!("conflict")
    );
    let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert_eq!(held["body"], json!(body), "the doc is intact");

    let out = call(
        &server,
        3,
        "tasqx_update_memory",
        json!({ "id": id, "body": "a real edit", "replace_body": true }),
    );
    assert!(!is_error(&out), "{out}");
}

/// Promotion is final and archives the note, so a host gating on
/// `destructiveHint` must gate it (D241 addendum).
#[test]
fn promoting_a_note_is_destructive() {
    let tools = listed_annotations();
    let promote = &tools
        .iter()
        .find(|(n, _)| n == "tasqx_promote_note")
        .expect("listed")
        .1;
    assert_eq!(promote["destructiveHint"], json!(true));
}

/// A cut row written back would destroy the note's tail for good — notes have
/// no undo (D241) — so `tasqx_update_note` refuses a body that is a strict
/// prefix of the stored one, while a real edit still lands (D241 addendum).
#[test]
fn a_cut_note_body_written_back_is_refused_and_a_real_edit_passes() {
    let engine = engine();
    tasqx_core::dispatch(&engine, "note.add", &json!({ "body": "keep every word" }))
        .expect("note.add");
    let server = McpServer::new(&engine, Scope::Write);

    let page = tool_text(&call(
        &server,
        1,
        "tasqx_list_notes",
        json!({ "max_body_bytes": 5 }),
    ));
    let cut = page["notes"][0].clone();
    assert_eq!(cut["body_truncated"], json!(true), "{cut}");
    let out = call(
        &server,
        2,
        "tasqx_update_note",
        json!({ "id": cut["id"], "body": cut["body"] }),
    );
    assert!(is_error(&out), "{out}");
    assert_eq!(
        out["result"]["structuredContent"]["error"]["code"],
        json!("conflict")
    );
    let held = tasqx_core::dispatch(&engine, "note.get", &json!({ "id": 1 })).expect("get");
    assert_eq!(held["body"], json!("keep every word"), "the note is intact");

    let out = call(
        &server,
        3,
        "tasqx_update_note",
        json!({ "id": 1, "body": "keep every word, and more" }),
    );
    assert!(!is_error(&out), "{out}");
    let out = call(
        &server,
        4,
        "tasqx_update_note",
        json!({ "id": 1, "body": "new text" }),
    );
    assert!(
        !is_error(&out),
        "a shorter body that is not a prefix is an edit: {out}"
    );
}
