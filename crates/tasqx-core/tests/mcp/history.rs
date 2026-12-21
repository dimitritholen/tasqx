//! The annotation history of one task is bounded on the way out, by page and by
//! body, and a caller can raise either.

use crate::common::{engine, is_error, mcp_call as call};
use crate::tool_json;
use serde_json::json;
use tasqx_core::{Engine, McpServer, Scope};

/// A task whose history is long enough to have been the problem.
fn task_with_annotations(engine: &Engine, n: usize) {
    engine
        .task_add(&json!({ "title": "a task worth reading" }))
        .expect("add");
    for i in 0..n {
        engine
            .annotation_add(&json!({
                "ref": 1,
                "body": format!("### Step {i}\n\nWhat was decided, why, and what it cost — a body \
                    of roughly the size the annotations in this project actually reach when a \
                    task is worked over several days.\n"),
            }))
            .expect("annotate");
    }
}

/// `tasqx_get_task` must not hand back a payload no client can accept.
///
/// The reported failure: a real feature task with five days of annotations
/// returned ~58 KB and blew through an MCP client's tool-output limit, so the
/// task with the richest history was the one the tool could not return. The
/// core answers `task.get` whole on purpose — the JSON API has read that way
/// since v1 was frozen — so the bound belongs HERE, at the transport that has
/// the limit, alongside the two defaults `tools_call` already supplies
/// (`expected_rev` and `client`).
///
/// The budget is a row count, not a byte cap: bodies are unbounded text and no
/// page size can promise bytes. What this asserts is that a realistically sized
/// history of the length that caused the report now fits.
#[test]
fn get_task_bounds_a_long_history_when_the_caller_names_no_page_size() {
    let engine = engine();
    task_with_annotations(&engine, 200);
    let server = McpServer::new(&engine, Scope::Read);

    // `include_json: true`: the page this asserts on is read from the machine
    // block, and D151 made that block opt-in. The page size is still unnamed,
    // which is what this test is about.
    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    assert!(!is_error(&out));
    let json = tool_json(&out);
    assert_eq!(json["annotations_total"], json!(200));
    let returned = json["annotations"].as_array().expect("annotations").len();
    assert!(
        returned < 200,
        "an unbounded default is the defect: {returned} annotations came back"
    );
    assert!(
        json["annotations_next_offset"].as_u64().is_some(),
        "an elided history must name the offset that continues it, or the rest is unreachable"
    );

    let bytes: usize = out["result"]["content"]
        .as_array()
        .expect("content blocks")
        .iter()
        .map(|b| b["text"].as_str().unwrap_or("").len())
        .sum();
    assert!(
        bytes < 32_768,
        "the whole response is {bytes} bytes; the report's 58 KB is what this bound exists to \
         prevent"
    );
}

/// A caller that names its own page size keeps it, and can still ask for
/// everything — the same "explicit wins" rule `expected_rev` and `client` follow.
#[test]
fn an_explicit_annotations_limit_overrides_the_transport_default() {
    let engine = engine();
    task_with_annotations(&engine, 40);
    let server = McpServer::new(&engine, Scope::Read);

    let three = tool_json(&call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 3, "include_json": true }),
    ));
    assert_eq!(three["annotations"].as_array().unwrap().len(), 3);

    let all = tool_json(&call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 40, "include_json": true }),
    ));
    assert_eq!(all["annotations"].as_array().unwrap().len(), 40);
    assert!(all["annotations_next_offset"].is_null());
}

/// A short history is returned whole and says nothing about paging — the bound
/// must not turn every task into a paginated one.
#[test]
fn a_short_history_is_returned_whole_and_advertises_no_next_page() {
    let engine = engine();
    task_with_annotations(&engine, 2);
    let server = McpServer::new(&engine, Scope::Read);

    let json = tool_json(&call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    ));
    assert_eq!(json["annotations"].as_array().unwrap().len(), 2);
    assert_eq!(json["annotations_total"], json!(2));
    assert!(json["annotations_next_offset"].is_null());
}

/// The shape the field report actually hit: FEW annotations, each enormous.
///
/// A row count cannot bound this and the first version of the fix did not. The
/// task that blew the client's limit carried eleven bodies, not two hundred, so
/// a page size of twenty returned every one of them and changed nothing —
/// measured on the live store at 29 KB of JSON, doubled by the D49 two-block
/// response. The bound has to be measured in the unit the limit is expressed
/// in.
#[test]
fn get_task_shrinks_its_page_until_the_response_fits_the_budget() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "eleven very long notes" }))
        .expect("add");
    // ~6 KB each: eleven of them is the reported payload, and no row count
    // short of one gets under a budget on its own.
    let body = "detail ".repeat(900);
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\n{body}\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_get_task", json!({ "ref": 1 }));
    assert!(!is_error(&out));
    let bytes: usize = out["result"]["content"]
        .as_array()
        .expect("content blocks")
        .iter()
        .map(|b| b["text"].as_str().unwrap_or("").len())
        .sum();
    assert!(
        bytes < 24_576,
        "the response is {bytes} bytes: a page of twenty returns all eleven of these, so a row \
         count alone never bounded the case that was reported"
    );

    // Shrinking to fit spends the duplicate JSON block first, so the machine
    // block is gone by the time the page is cut — the counts are read from the
    // view, which is where the reader would find them too.
    let view = out["result"]["content"][0]["text"]
        .as_str()
        .expect("the view");
    assert!(
        view.contains("of 11"),
        "a response shrunk to fit must still say how much history it left out:\n{view}"
    );
    assert!(
        view.contains("annotations_offset"),
        "and how to reach it:\n{view}"
    );
    let returned = view.matches("## Note ").count();
    assert!(
        (1..11).contains(&returned),
        "expected a shrunk page, got {returned} of 11"
    );
}

/// The budget holds for an explicit page size too (D148, superseding D66's
/// exemption).
///
/// The field report: `tasqx_get_task {ref: 609, include_json: false,
/// annotations_limit: 5}` answered **244,633 bytes** against a 24,576-byte
/// budget, and the same call with NO limit answered 245,038 — naming a limit
/// removed the bound, and the client refused the tool result either way. An
/// exemption a caller can only discover by blowing their client's output limit
/// is not an escape hatch; `max_body_bytes` is, and it says what it costs.
#[test]
fn an_explicit_limit_over_budget_is_answered_view_only() {
    let engine = engine();
    engine.task_add(&json!({ "title": "big" })).expect("add");
    let body = "detail ".repeat(900);
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\n{body}\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 11 }),
    );
    assert!(!is_error(&out));
    let sent = serde_json::to_string(&out).expect("json").len();
    assert!(
        sent < 24_576,
        "an explicit limit used to exempt the whole response; this one is {sent} bytes"
    );

    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(
        blocks.len(),
        1,
        "the rendered view alone is the answer (D151), and the bound is what is on trial here"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.contains("of 11"),
        "a cut page still says how much of the history it holds:\n{view}"
    );
    assert!(
        view.contains("annotations_offset"),
        "and how to reach the rest:\n{view}"
    );
    let shown = view.matches("## Note ").count();
    assert!(
        (1..11).contains(&shown),
        "expected the page cut to what fits, got {shown} of 11"
    );
}

/// The budget spends the JSON block before it spends annotations.
///
/// D49 ships two blocks: the rendered view and the same result as pretty JSON.
/// On a task whose bulk is annotation prose that is the *same text twice*, so
/// half of every oversized response is a duplicate — and under the byte budget
/// the duplicate is paid for in annotations the reader never sees. The view is
/// what leads and what a model reads (D49's own reason for the order), so when
/// something has to go, the redundant block goes first and the history gets the
/// room.
///
/// Driven with `include_json: true`, because the spend ORDER is what this pins
/// and since D151 there is nothing to spend unless the caller asked for it.
#[test]
fn an_oversized_response_drops_the_duplicate_json_before_it_drops_history() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "eleven long notes" }))
        .expect("add");
    let body = "detail ".repeat(900);
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\n{body}\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);
    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    assert!(!is_error(&out));

    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(
        blocks.len(),
        1,
        "the duplicate JSON block must be the first thing sacrificed, not the last"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.len() < 24_576,
        "the surviving block still has to fit: {} bytes",
        view.len()
    );
    // Silent omission of a whole block is the failure shape this repo keeps
    // paying for: the reader has to be told what is not there and how to get it.
    assert!(
        view.contains("include_json") && view.contains("annotations_limit"),
        "an omitted JSON block must name the argument that asked for it and the one that \
         pages the history:\n{view}"
    );
    let shown = view.matches("## Note ").count();
    assert!(
        shown >= 3,
        "dropping the duplicate should buy annotations, got {shown} of 11"
    );
}

/// A caller that named its own page size keeps BOTH blocks whenever the answer
/// fits — the budget is a bound, not a policy of dropping the machine block.
///
/// This is what D148 leaves of D66's exemption: the frozen machine-readable
/// shape stays reachable for every task whose answer fits, and the answers that
/// do not fit are the ones a client was refusing anyway. Reachable by asking —
/// `include_json: true` since D151.
#[test]
fn an_explicit_limit_whose_answer_fits_keeps_both_blocks() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "eleven short notes" }))
        .expect("add");
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\nshort.\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);
    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 11, "include_json": true }),
    );
    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(
        blocks.len(),
        2,
        "a page that fits is answered exactly as asked, both blocks"
    );
    assert_eq!(tool_json(&out)["annotations"].as_array().unwrap().len(), 11);
}

/// The reported defect, end to end: ONE 240,000-byte annotation, read with an
/// explicit page size and with none, both under the budget (D148).
///
/// The page size was never the lever here. The bisection's floor is one whole
/// annotation, and this task's one annotation is ten times the budget on its
/// own, so every page from 20 down to 1 answered the same quarter of a
/// megabyte. `max_body_bytes` is the lever that was missing, and the transport
/// applies it by default.
#[test]
fn one_enormous_annotation_fits_the_budget_at_every_page_size() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "one enormous note" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "z".repeat(240_000) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    for (id, args) in [
        (
            1,
            json!({ "ref": 1, "include_json": false, "annotations_limit": 5 }),
        ),
        (2, json!({ "ref": 1 })),
    ] {
        let out = call(&server, id, "tasqx_get_task", args.clone());
        assert!(!is_error(&out), "{args}: {out}");
        let sent = serde_json::to_string(&out).expect("json").len();
        assert!(
            sent < 24_576,
            "{args} answered {sent} bytes; the field report measured 244,633 and 245,038"
        );
        let view = out["result"]["content"][0]["text"]
            .as_str()
            .expect("the view");
        assert!(
            view.contains("truncated: 240000 bytes"),
            "the cut has to be MARKED, with the original size on it:\n{view}"
        );
        assert!(
            view.contains("`max_body_bytes: 240000`"),
            "and name the exact call that reads the note whole:\n{view}"
        );
    }
}

/// The cut is visible in the machine block too, on the rows it happened to,
/// and only on those rows.
#[test]
fn the_json_block_marks_which_bodies_were_cut() {
    let engine = engine();
    engine.task_add(&json!({ "title": "mixed" })).expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "small enough" }))
        .expect("annotate");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "y".repeat(30_000) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "max_body_bytes": 1_000, "include_json": true }),
    );
    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(blocks.len(), 2, "capped, this answer fits both blocks");
    let rows = tool_json(&out)["annotations"]
        .as_array()
        .expect("annotations")
        .clone();
    assert!(
        rows[0].get("body_truncated").is_none() && rows[0].get("body_bytes").is_none(),
        "the small note is untouched: {}",
        rows[0]
    );
    assert_eq!(rows[1]["body_truncated"], json!(true));
    assert_eq!(rows[1]["body_bytes"], json!(30_000));
    assert_eq!(rows[1]["body"].as_str().expect("body").len(), 1_000);
}

/// Raising the cap is the deliberate escape, and it is answered as asked.
///
/// The floor stays what D63 set it at — one whole annotation — so a caller who
/// raises `max_body_bytes` past the budget on purpose, with
/// `annotations_limit: 1` so it is one note and not a history, gets every byte
/// of that note. What changed is that this now takes an argument that says what
/// it is doing, rather than being what any page size at all did by accident.
#[test]
fn a_raised_cap_returns_the_whole_body_on_purpose() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "one enormous note" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "z".repeat(240_000) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({
            "ref": 1, "include_json": false,
            "annotations_limit": 1, "max_body_bytes": 300_000
        }),
    );
    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(blocks.len(), 1, "`include_json: false` was asked for");
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.contains(&"z".repeat(240_000)),
        "the whole body, uncut: {} bytes of view",
        view.len()
    );
    assert!(
        !view.contains("truncated:"),
        "and nothing claiming it was cut"
    );
}

/// The cap reaches the engine through `tasqx_brief_task` as well — the brief's
/// task half is `task.get`'s own result (D136), so an uncapped one is the same
/// oversized answer with a neighbourhood stapled to it.
#[test]
fn the_brief_takes_the_body_cap_too() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "briefed" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "y".repeat(30_000) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_brief_task",
        json!({ "ref": 1, "max_body_bytes": 500 }),
    );
    assert!(!is_error(&out), "the brief must accept the cap: {out}");
    let sent = serde_json::to_string(&out).expect("json").len();
    assert!(sent < 24_576, "the brief is bounded too: {sent} bytes");

    // And the default cap applies with nothing named at all.
    let defaulted = call(&server, 2, "tasqx_brief_task", json!({ "ref": 1 }));
    assert!(!is_error(&defaulted));
    let view = defaulted["result"]["content"][0]["text"]
        .as_str()
        .expect("the view");
    assert!(
        view.contains("truncated: 30000 bytes"),
        "the transport's own default cap has to reach the brief:\n{}",
        &view[..view.len().min(600)]
    );
}
