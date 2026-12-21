//! What `task.start` and `task.done` record about tokens: the correlation params in
//! their events (#12), and the self-report a `done` may carry (#13, D167).

use crate::common::{count, engine};
use crate::support::event_payload;
use serde_json::json;
use tasqx_core::{dispatch, ErrorCode};

#[test]
fn start_and_done_events_carry_the_correlation_params() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    e.task_start(&json!({
        "ref": sid,
        "session_id": "sess-1",
        "transcript_path": "/home/me/.claude/projects/x/sess-1.jsonl",
        "client": "claude-code 2.1.0",
    }))
    .unwrap();
    let start = event_payload(&e, "start");
    assert!(start["interval_started"].is_string());
    assert_eq!(start["session_id"], "sess-1");
    assert_eq!(
        start["transcript_path"],
        "/home/me/.claude/projects/x/sess-1.jsonl"
    );
    assert_eq!(start["client"], "claude-code 2.1.0");

    e.task_done(&json!({ "ref": sid, "session_id": "sess-1", "client": "claude-code 2.1.0" }))
        .unwrap();
    let done = event_payload(&e, "done");
    assert!(done["completed"].is_string());
    assert_eq!(done["session_id"], "sess-1");
    assert_eq!(done["client"], "claude-code 2.1.0");
    // A key not supplied stays ABSENT, not null — a human's `tasqx done 4`
    // must not grow null fields on every event.
    assert!(done.get("transcript_path").is_none());
}

#[test]
fn a_plain_start_and_done_carry_no_correlation_keys() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid })).unwrap();
    let start = event_payload(&e, "start");
    assert_eq!(
        start.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["interval_started"],
        "no correlation given, no new keys: {start}"
    );
    e.task_done(&json!({ "ref": sid })).unwrap();
    let done = event_payload(&e, "done");
    // `interval_started` is D189's, not a correlation key: completing a
    // running task names the interval it closed.
    assert_eq!(
        done.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["completed", "from", "interval_started"],
        "no correlation given, no new keys: {done}"
    );
}

/// D35: an empty correlation string is a present value with no meaning here,
/// so it is refused naming the param rather than silently absent.
#[test]
fn empty_correlation_strings_are_refused() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let err = e
        .task_done(&json!({ "ref": sid, "session_id": "" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("session_id"), "{}", err.message);
}

// ---- #13 self-report on task.done ------------------------------------------------

#[test]
fn task_done_with_token_counts_records_a_self_report_measurement() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let r = e
        .task_done(&json!({
            "ref": sid,
            "session_id": "sess-2",
            "tool": "cursor",
            "model": "gpt-5.4",
            "input_tokens": 800,
            "output_tokens": 120,
        }))
        .unwrap();
    assert_eq!(r["status"], "done");

    // One measurement row, fixed source and confidence, absent counts 0.
    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    let m = &got["tokens"][0];
    assert_eq!(m["tool"], "cursor");
    assert_eq!(m["source"], "self-report");
    assert_eq!(m["confidence"], "medium");
    assert_eq!(m["model"], "gpt-5.4");
    assert_eq!(m["input_tokens"], 800);
    assert_eq!(m["output_tokens"], 120);
    assert_eq!(m["cache_read_tokens"], 0);
    assert_eq!(m["cache_creation_tokens"], 0);

    // ONE event for the whole mutation — the measurement rides in the done
    // payload, there is no separate token.add event.
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events WHERE op='token.add'"),
        0
    );
    let done = event_payload(&e, "done");
    assert_eq!(done["session_id"], "sess-2");
    assert_eq!(done["tokens"], *m, "the done event echoes the measurement");
}

/// Over MCP the agent usually passes no `tool` — the injected `client` is the
/// attribution fallback.
#[test]
fn task_done_self_report_tool_defaults_to_the_client() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": sid, "client": "claude-code 2.1.0", "output_tokens": 42 }))
        .unwrap();
    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(got["tokens"][0]["tool"], "claude-code 2.1.0");
}

#[test]
fn task_done_token_counts_without_any_attribution_are_refused() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let err = e
        .task_done(&json!({ "ref": sid, "input_tokens": 10 }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("tool"), "{}", err.message);

    // The refusal happened before the lock: the task is still open and no
    // partial write survived.
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "pending"
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
}

/// `tool` and `model` are recorded without a token count, not refused.
///
/// They used to be refused, on the D33 rule that a value changing nothing must
/// not answer `ok` — and while they were dropped on the floor, that was right.
/// The rule was applied to the wrong half: the fix is to make the value change
/// something. **An agent does not know its own token spend** — no harness hands
/// the model a running count — so the refusal read "supply a number you cannot
/// observe, or forfeit recording the tool and model you can". Callers took the
/// second option, and the store filled with completions attributed to nobody.
///
/// No measurement is written: a zero-count `token_usage` row would be a phantom
/// measurement that every later sum counts as real, which is worse than none.
/// The facts land on the completion event beside the correlation keys, where
/// the attribution pipeline already looks.
#[test]
fn task_done_records_tool_and_model_without_any_count() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let out = e
        .task_done(&json!({ "ref": sid, "tool": "cursor", "model": "claude-opus-5" }))
        .expect("a completion that names its tool must not be refused");

    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM token_usage"),
        0,
        "no counts were given, so a measurement here would be invented"
    );
    let payload = event_payload(&e, "done");
    assert_eq!(payload["tool"], json!("cursor"));
    assert_eq!(payload["model"], json!("claude-opus-5"));
    assert!(
        payload.get("tokens").is_none(),
        "the `tokens` key means a measurement was made; nothing was measured"
    );
    let hint = out["tokens_hint"].as_str().expect("a hint");
    assert!(
        hint.contains("recorded"),
        "the response must say what WAS recorded, not only what was missing: {hint}"
    );
}

/// One rule, not two: what the caller named is on the event whether or not a
/// measurement was also written. The measurement is the fact; the event is the
/// audit of the call, and a caller who names a tool has said something about
/// the call either way.
#[test]
fn the_event_names_the_tool_and_model_alongside_a_measurement_too() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({
        "ref": sid, "tool": "cursor", "model": "claude-opus-5", "input_tokens": 12
    }))
    .expect("done");

    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 1);
    let payload = event_payload(&e, "done");
    assert_eq!(payload["tool"], json!("cursor"));
    assert_eq!(payload["model"], json!("claude-opus-5"));
    assert!(payload.get("tokens").is_some());
}

#[test]
fn task_done_without_token_params_writes_no_measurement() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": sid })).unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
    assert!(event_payload(&e, "done").get("tokens").is_none());
}

/// #211: the hint is a claim about the TASK's measurement state, not about
/// whether THIS `task.done` call carried params. A task that already
/// self-reported through `token.add` before completion (a legitimate calling
/// order) must not be told "no token counts were self-reported" on a bare
/// `task.done` — the agent will obey the hint, and following it here is
/// exactly the double-count #208 refuses.
#[test]
fn tokens_hint_reflects_a_self_report_already_on_the_task() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "medium",
        "input_tokens": 9000, "output_tokens": 4000, "cache_read_tokens": 100_000,
        "cache_creation_tokens": 8000,
    }))
    .unwrap();

    let r = e.task_done(&json!({ "ref": sid })).unwrap();
    let hint = r["tokens_hint"]
        .as_str()
        .expect("tokens_hint must be present");
    assert!(
        !hint.contains("no token counts were self-reported"),
        "the task already self-reported; the hint must not claim otherwise: {hint}"
    );
    assert!(
        hint.contains("self-report"),
        "the hint should name the existing self-report: {hint}"
    );
}

// ---- total_tokens: the unsplit count (D167) ------------------------------------

/// A harness that reports one number (#615, #641) records it as its own
/// measurement kind: `total_tokens`, never guessed into the four buckets.
#[test]
fn task_done_with_total_tokens_records_an_unsplit_measurement() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let done = dispatch(
        &e,
        "task.done",
        &json!({ "ref": sid, "tool": "claude-code", "total_tokens": 21145 }),
    )
    .unwrap();
    assert!(
        done.get("tokens_hint").is_none(),
        "a count was given: {done}"
    );

    let t = dispatch(&e, "task.get", &json!({ "ref": sid })).unwrap();
    let m = &t["tokens"][0];
    assert_eq!(m["total_tokens"], 21145, "{m}");
    for k in [
        "input_tokens",
        "output_tokens",
        "cache_read_tokens",
        "cache_creation_tokens",
    ] {
        assert_eq!(m[k], 0, "an unsplit total is never folded into {k}: {m}");
    }
    assert_eq!(m["source"], "self-report");
    assert_eq!(m["confidence"], "medium");
    // Split measurements say so too: the key is always present.
    let other = e.task_add(&json!({ "title": "u" })).unwrap()["short_id"].clone();
    dispatch(
        &e,
        "task.done",
        &json!({ "ref": other, "tool": "x", "input_tokens": 5 }),
    )
    .unwrap();
    let t = dispatch(&e, "task.get", &json!({ "ref": other })).unwrap();
    assert_eq!(t["tokens"][0]["total_tokens"], 0);
}

/// A total beside a split count would be two answers to one question; which
/// one a report should believe is not something the store can decide.
#[test]
fn total_tokens_beside_a_split_count_is_refused() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let err = dispatch(
        &e,
        "task.done",
        &json!({ "ref": sid, "tool": "x", "total_tokens": 10, "input_tokens": 4 }),
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("total_tokens"), "{}", err.message);
    let err = e
        .token_add(&json!({
            "ref": sid, "tool": "x", "source": "self-report", "confidence": "medium",
            "total_tokens": 10, "output_tokens": 4
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
}
