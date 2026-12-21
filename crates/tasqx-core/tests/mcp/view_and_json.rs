//! The rendered view and the JSON block: which one a caller gets by default (D151),
//! which one gives way to the budget, and what the notice says of it.

use crate::common::{engine, is_error, mcp_call as call};
use crate::tool_json;
use serde_json::json;
use tasqx_core::{Engine, McpServer, Scope};

/// An ordinary task asked for both blocks gets both, no note, nothing to
/// notice: the budget is a bound on oversized answers, not a policy.
#[test]
fn a_response_within_budget_carries_both_blocks_when_asked_for() {
    let engine = engine();
    engine.task_add(&json!({ "title": "small" })).expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "a short note" }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);
    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(blocks.len(), 2);
    assert!(!blocks[0]["text"].as_str().unwrap().contains("omitted"));
}

// ---- D72: the bytes the caller already holds --------------------------------

/// `include_json: false` returns the rendered view alone — spelled out, and as
/// the default D151 made it.
///
/// D49 ships the result twice — once formatted, once as escaped JSON. Measured
/// on a live task with ONE annotation, the JSON block was 54% of a 6,375-byte
/// response and 66% of a 1,351-byte one read with `annotations_limit: 0`, so
/// since D151 it is sent only when asked for. Not "at any size" any more: the
/// view-only answer goes through the same budget as the two-block one, which
/// `a_view_only_answer_is_still_bounded` pins.
#[test]
fn include_json_false_returns_the_view_alone() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "parse the statements" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "a".repeat(600) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Write);

    let both = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = both["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 2, "a caller that asks for both gets both");

    let view_only = call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": false }),
    );
    let one = view_only["result"]["content"].as_array().expect("blocks");
    assert_eq!(one.len(), 1, "the view, and nothing restating it");
    assert!(
        !is_error(&view_only),
        "`include_json` must never reach the params gate: {view_only}"
    );

    let big = serde_json::to_string(&both).expect("json").len();
    let small = serde_json::to_string(&view_only).expect("json").len();
    assert!(
        small * 2 <= big,
        "dropping the duplicate has to actually drop it: {small} vs {big}"
    );

    // And it is the bare view: the over-budget notice explains an omission the
    // caller did not choose, so appending it here would be a false sentence
    // charged at ~300 bytes — most of what declining the block was to save.
    let text = one[0]["text"].as_str().expect("text");
    assert!(
        !text.contains("response budget"),
        "a chosen omission is not an over-budget omission: {}",
        &text[text.len().saturating_sub(300)..]
    );
}

// ---- D151: the view alone is what a caller who says nothing gets ------------

/// A `tasqx_get_task` call that names no `include_json` gets ONE block, and it
/// is the rendered view — the JSON is there for the asking and not before.
///
/// Measured over 36 hours of transcripts, `tasqx_get_task` and
/// `tasqx_brief_task` returned 150 KB of the 373 KB tasqx sent back, every
/// call made by a model, which reads the view. D72's opt-out was passed in
/// none of the 42 calls, so D151 moved the default to where the observed
/// caller already was.
#[test]
fn the_default_answer_is_the_view_alone() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "read me" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "one short note" }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_get_task", json!({ "ref": 1 }));
    assert!(!is_error(&out));
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(
        blocks.len(),
        1,
        "the default answer is one block: {blocks:?}"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(view.starts_with("## #"), "and it is the view:\n{view}");
    // Nothing was dropped that the caller asked for, so nothing is explained.
    assert!(
        !view.contains("Machine-readable JSON omitted"),
        "a chosen answer is not an omission:\n{view}"
    );

    let asked = call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = asked["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 2, "asked for, the machine block is sent");
    assert_eq!(
        tool_json(&asked)["short_id"],
        json!(1),
        "and it is the same result, parseable"
    );
}

/// The same rule one tool over: a brief answers the view alone, and its JSON
/// half — the larger of the two, since it restates the neighbourhood and every
/// memory snippet — is opt-in.
#[test]
fn the_default_brief_is_the_view_alone() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "brief me" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "one short note" }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_brief_task", json!({ "ref": 1 }));
    assert!(!is_error(&out));
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(
        blocks.len(),
        1,
        "the default brief is one block: {blocks:?}"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(view.starts_with("## #"), "and it is the view:\n{view}");
    assert!(
        !view.contains("Machine-readable JSON omitted"),
        "nothing asked for was dropped:\n{view}"
    );

    let asked = call(
        &server,
        2,
        "tasqx_brief_task",
        json!({ "ref": 1, "include_json": true }),
    );
    assert_eq!(
        asked["result"]["content"].as_array().expect("blocks").len(),
        2,
        "asked for, the machine block is sent"
    );
    assert_eq!(tool_json(&asked)["task"]["short_id"], json!(1));
}

/// The view-only answer is BOUNDED, which is the half of D72 that D151 had to
/// take back.
///
/// `include_json: false` used to return before the budget ran — "the view, at
/// any size" — bounded only by D148's per-body cap. As an opt-in that was
/// survivable; as the default it would hand a client a twenty-annotation page
/// of 16 KB bodies, which is 320 KB and the exact failure D148 exists to
/// remove. So the bisection runs over the view alone, and the view's own
/// heading is what says which page it holds.
#[test]
fn a_view_only_answer_is_still_bounded() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "eleven very long notes" }))
        .expect("add");
    // ~6 KB each, each one well under the body cap: nothing here is truncated,
    // so the only lever is the page.
    let body = "detail ".repeat(900);
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\n{body}\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_get_task", json!({ "ref": 1 }));
    assert!(!is_error(&out));
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 1, "one block, as the default promises");
    let sent = serde_json::to_string(&out).expect("json").len();
    assert!(
        sent < 24_576,
        "the view-only answer is {sent} bytes: the default may not be the unbounded path"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.contains("of 11") && view.contains("annotations_offset"),
        "the view's own heading is the whole notice: what it holds, and how to read the \
         rest:\n{view}"
    );
    assert!(
        !view.contains("Machine-readable JSON omitted"),
        "and it explains no omission, because the caller chose this answer:\n{view}"
    );

    // Saying it out loud is the same answer as saying nothing.
    let spelled = call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": false }),
    );
    assert_eq!(
        out["result"]["content"], spelled["result"]["content"],
        "`include_json: false` is the default spelled out, not a second behaviour"
    );
}

/// The brief's view-only answer is bounded the same way, over its own lever:
/// the memory page (D136/D66), never the task half or the neighbourhood.
///
/// The fixture makes MEMORY the overflow on purpose — ten long-titled rulings
/// the derived query finds — because the brief's bisection has no other lever,
/// and before D151 a default call returned every byte of them without asking
/// the budget anything.
#[test]
fn a_view_only_brief_is_still_bounded() {
    let engine = engine();
    // Each ruling's own title is what the section spends its bytes on: the
    // snippet beside it is a dozen tokens, so a page of ten is the overflow.
    let padding = "retention ".repeat(300);
    for i in 0..12 {
        engine
            .memory_add(&json!({
                "title": format!("kafka retention ruling {i} — {padding}"),
                "body": "kafka retention is seven days, and the compaction runs nightly"
            }))
            .expect("doc");
    }
    engine
        .task_add(&json!({ "title": "kafka retention" }))
        .expect("add");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_brief_task", json!({ "ref": 1 }));
    assert!(!is_error(&out), "{out}");
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 1, "one block, as the default promises");
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.len() <= 24_576,
        "the view-only brief is {} bytes: the memory page is the lever and it was not pulled",
        view.len()
    );
    let shown = view.matches("kafka retention ruling").count();
    assert!(
        (1..10).contains(&shown),
        "expected the memory page cut to what fits, got {shown} rulings"
    );
    assert!(
        !view.contains("Machine-readable JSON omitted"),
        "and no notice: nothing the caller asked for was dropped:\n{}",
        &view[..view.len().min(400)]
    );
}

/// D220: a brief whose TASK half is the overflow — twenty 2 KB notes and no
/// memory to spend — used to leave the bisection with no lever and send the
/// whole 40 KB anyway. The annotation page is the second lever: the answer
/// fits, and the view names the `annotations_offset` that reads the rest.
fn long_history(engine: &Engine) {
    engine
        .task_add(&json!({ "title": "a long history" }))
        .expect("add");
    for i in 0..20 {
        engine
            .annotation_add(
                &json!({ "ref": 1, "body": format!("note {i:02} {}", "x".repeat(2_040)) }),
            )
            .expect("annotate");
    }
}

#[test]
fn a_long_history_brief_is_cut_to_the_annotation_page_that_fits() {
    let engine = engine();
    long_history(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    // Unnamed, and with a caller-named memory page: naming `memory_limit` is
    // not an exemption from the history's budget.
    for (id, args) in [
        (1, json!({ "ref": 1 })),
        (2, json!({ "ref": 1, "memory_limit": 5 })),
    ] {
        let out = call(&server, id, "tasqx_brief_task", args);
        assert!(!is_error(&out), "{out}");
        let view = out["result"]["content"][0]["text"]
            .as_str()
            .expect("the view");
        assert!(
            view.len() <= 24_576,
            "the brief is {} bytes: the annotation page is the lever",
            view.len()
        );
        let shown = view.matches("note ").count();
        assert!((1..20).contains(&shown), "cut to what fits, got {shown}");
        assert!(view.contains("note 19 "), "the page is the newest notes");
        assert!(
            view.contains(&format!("`annotations_offset: {shown}`")),
            "the view names the call that reads the rest:\n{}",
            &view[..view.len().min(600)]
        );
    }

    // And that call works: the brief takes the offset `tasqx_get_task` does.
    let older = call(
        &server,
        3,
        "tasqx_brief_task",
        json!({ "ref": 1, "annotations_offset": 15, "annotations_limit": 5 }),
    );
    assert!(!is_error(&older), "{older}");
    let view = older["result"]["content"][0]["text"]
        .as_str()
        .expect("view");
    assert!(view.contains("note 00 ") && view.contains("note 04 "));
    assert!(!view.contains("note 05 "), "only the page asked for");
}

/// The notice for a dropped JSON block names the BRIEF's levers, not
/// `task.get`'s alone, and is counted inside the budget.
#[test]
fn a_brief_that_drops_its_json_block_says_which_levers_it_has() {
    let engine = engine();
    long_history(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_brief_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 1, "the JSON went first");
    let text = blocks[0]["text"].as_str().expect("text");
    assert!(text.len() <= 24_576, "{} bytes", text.len());
    assert!(
        text.contains("Machine-readable JSON omitted") && text.contains("`memory_limit`"),
        "the brief's own notice:\n{}",
        &text[text.len().saturating_sub(900)..]
    );
}

/// The argument is consumed by the transport, never forwarded.
///
/// `check_params` refuses any key the method does not accept, so a forwarded
/// `include_json` would be an instant `bad_request` — which is the failure
/// mode this test pins, alongside the one where a caller who names it also
/// names a page size.
#[test]
fn include_json_is_stripped_before_the_params_gate_on_every_path() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    for i in 0..3 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("note {i}") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Write);
    for (id, args) in [
        (1, json!({ "ref": 1, "include_json": false })),
        (2, json!({ "ref": 1, "include_json": true })),
        (
            3,
            json!({ "ref": 1, "include_json": false, "annotations_limit": 2 }),
        ),
        (
            4,
            json!({ "ref": 1, "include_json": false, "annotations_offset": 1 }),
        ),
    ] {
        let result = call(&server, id, "tasqx_get_task", args.clone());
        assert!(
            !is_error(&result),
            "`{args}` was refused: {}",
            result["result"]["content"][0]["text"]
        );
        let want = if args["include_json"] == json!(true) {
            2
        } else {
            1
        };
        assert_eq!(
            result["result"]["content"]
                .as_array()
                .expect("blocks")
                .len(),
            want,
            "block count for {args}"
        );
    }
}

/// The omission notice may not say a thing the server no longer does.
///
/// It used to read: naming `annotations_limit` "returns both blocks
/// **unbounded** — that is an opt-out of the budget, not a page within it".
/// D148 removed that exemption, so the sentence became an instruction to make
/// a call that no longer exists, printed on the response that had just been
/// cut to fit. What the notice owes the reader now is what IS true: they asked
/// for both blocks, the two together were too big, the view carries the same
/// annotations and its own heading says how much of the history it holds, and
/// an oversized body is cut with a marker naming `max_body_bytes`. Since D151
/// the notice is only ever produced on that path — the view alone is the
/// default and explains nothing, because nothing asked for was dropped — so
/// this call names `include_json: true`.
#[test]
fn the_json_omission_notice_states_the_rule_the_server_now_follows() {
    let engine = engine();
    engine.task_add(&json!({ "title": "long" })).expect("add");
    for i in 0..12 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("{} #{i}", "z".repeat(3000)) }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let result = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = result["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 1, "the premise: this response is over budget");
    let text = blocks[0]["text"].as_str().expect("text");
    let tail = &text[text.len().saturating_sub(600)..];
    assert!(
        !text.contains("unbounded"),
        "no answer is unbounded any more: {tail}"
    );
    assert!(
        text.contains("include_json"),
        "the notice still names the way to spend the budget on history: {tail}"
    );
    assert!(
        text.contains("max_body_bytes"),
        "and the argument that governs one oversized body: {tail}"
    );

    // And the claim it no longer makes is false: naming the whole history is
    // answered inside the same budget, not outside it.
    let named = call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 12 }),
    );
    let big = serde_json::to_string(&named).expect("json").len();
    assert!(
        big < 24_576,
        "an explicit limit is bounded like every other answer: {big} bytes"
    );
}
