//! `token.add`: what it stores, the values it refuses, and when a self-report is
//! refused, allowed or a repeat of one that is already there.

use crate::common::{count, engine};
use serde_json::json;
use tasqx_core::{dispatch, ErrorCode};

#[test]
fn token_add_stores_a_measurement_and_task_get_reads_it_back() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let r = e
        .token_add(&json!({
            "ref": sid,
            "tool": "claude-code",
            "source": "log-parse",
            "model": "claude-fable-5",
            "input_tokens": 1200,
            "output_tokens": 340,
            "cache_read_tokens": 9000,
            "cache_creation_tokens": 50,
            "confidence": "high",
        }))
        .unwrap();
    let m = &r["measurement"];
    assert_eq!(m["tool"], "claude-code");
    assert_eq!(m["source"], "log-parse");
    assert_eq!(m["model"], "claude-fable-5");
    assert_eq!(m["input_tokens"], 1200);
    assert_eq!(m["output_tokens"], 340);
    assert_eq!(m["cache_read_tokens"], 9000);
    assert_eq!(m["cache_creation_tokens"], 50);
    assert_eq!(m["confidence"], "high");
    assert!(m["id"].is_string() && m["created"].is_string());

    // The read surface agrees with the write's answer, byte for byte.
    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(got["tokens"], json!([m.clone()]));

    // Exactly one event, carrying the measurement as its payload.
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events WHERE op='token.add'"),
        1
    );
}

/// The reminder_fire rule, applied here: a measurement is a fact about tokens
/// already spent, not an edit. The async writers of the later phases run
/// AFTER completion, and a rev bump from one of them would spuriously break a
/// client's `expected_rev` on a task the client never touched.
#[test]
fn token_add_does_not_bump_rev_or_modified() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let before = e.task_get(&json!({ "ref": sid })).unwrap();

    e.token_add(&json!({
        "ref": sid,
        "tool": "claude-code",
        "source": "self-report",
        "confidence": "medium",
        "input_tokens": 5,
    }))
    .unwrap();

    let after = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(after["_rev"], before["_rev"], "no rev bump");
    assert_eq!(after["modified"], before["modified"], "no modified bump");
}

#[test]
fn token_add_counts_default_to_zero_and_model_is_optional() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let m = e
        .token_add(&json!({
            "ref": sid,
            "tool": "cursor",
            "source": "self-report",
            "confidence": "low",
        }))
        .unwrap()["measurement"]
        .clone();
    assert_eq!(m["input_tokens"], 0);
    assert_eq!(m["output_tokens"], 0);
    assert_eq!(m["cache_read_tokens"], 0);
    assert_eq!(m["cache_creation_tokens"], 0);
    assert!(m["model"].is_null());
}

#[test]
fn token_add_refuses_values_outside_the_closed_vocabularies() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    // Unknown source: the message names the value AND the accepted set.
    let err = e
        .token_add(&json!({
            "ref": sid, "tool": "x", "source": "guesswork", "confidence": "high"
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("guesswork"), "{}", err.message);
    for s in tasqx_core::tokens::TOKEN_SOURCES {
        assert!(err.message.contains(s), "{} must list {s}", err.message);
    }

    // Unknown confidence, same contract.
    let err = e
        .token_add(&json!({
            "ref": sid, "tool": "x", "source": "otel", "confidence": "certain"
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("certain"), "{}", err.message);
    for c in tasqx_core::tokens::TOKEN_CONFIDENCE {
        assert!(err.message.contains(c), "{} must list {c}", err.message);
    }

    // A refusal writes nothing: no row, no event.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events WHERE op='token.add'"),
        0
    );
}

/// #216: `token.add` let a self-report declare `confidence: high` — the top
/// trust tier the SAME claim through `task.done`'s self-report path can never
/// reach (that path forces `medium`, unconditionally, and exposes no
/// `confidence` param at all). D50: "confidence describes verifiability, not
/// preference — an unverified claim does not become more checkable by being
/// preferred, and the trust hierarchy lives in `source`." `medium` and `low`
/// remain legitimate (a caller marking its own estimate as less trustworthy
/// than the default is not the inversion this guards against).
#[test]
fn a_self_report_cannot_claim_high_confidence() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let err = e
        .token_add(&json!({
            "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "high",
            "input_tokens": 1000,
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("high"), "{}", err.message);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);

    // Unaffected: `medium` and `low` are still accepted for a self-report,
    // and `high` is still accepted for a source that can actually earn it.
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "medium",
        "input_tokens": 1000,
    }))
    .unwrap();
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "low",
        "input_tokens": 1000,
    }))
    .unwrap();
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "otel", "confidence": "high",
        "input_tokens": 1000,
    }))
    .unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 3);
}

#[test]
fn token_add_requires_tool_and_refuses_a_negative_count() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let err = e
        .token_add(&json!({ "ref": sid, "source": "otel", "confidence": "high" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("tool"), "{}", err.message);

    let err = e
        .token_add(&json!({
            "ref": sid, "tool": "x", "source": "otel", "confidence": "high",
            "input_tokens": -5
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("input_tokens"), "{}", err.message);
}

/// `token.add` goes through the one dispatch table, so the params gate applies:
/// an unknown key is refused naming itself and the accepted set.
#[test]
fn token_add_is_dispatchable_and_gated() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let r = dispatch(
        &e,
        "token.add",
        &json!({ "ref": sid, "tool": "goose", "source": "otel", "confidence": "high" }),
    )
    .unwrap();
    assert_eq!(r["measurement"]["tool"], "goose");

    let err = dispatch(
        &e,
        "token.add",
        &json!({ "ref": sid, "tool": "goose", "source": "otel", "confidence": "high",
                 "extra": "nope" }),
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("extra"), "{}", err.message);
    assert!(err.message.contains("confidence"), "{}", err.message);
}

/// #221: the self-report side of the same replay defect — any MCP or HTTP
/// timeout a client retries doubles the ticket's recorded cost, silently and
/// with no way to remove either row. An `idempotency_key` lets a retried
/// `token.add` recognise its own earlier write and return it unchanged.
#[test]
fn a_replayed_self_report_with_the_same_idempotency_key_is_a_no_op() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let report = json!({
        "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "medium",
        "input_tokens": 1240, "output_tokens": 3105, "cache_read_tokens": 412_330,
        "cache_creation_tokens": 18_220, "idempotency_key": "turn-1",
    });
    let r1 = e.token_add(&report).unwrap();
    // The exact envelope, sent again (a client retry after a dropped ack).
    let r2 = e.token_add(&report).unwrap();

    assert_eq!(
        r1["measurement"]["id"], r2["measurement"]["id"],
        "a replay must return the SAME measurement, not mint a second one"
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 1);

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(
        got["tokens"].as_array().unwrap().len(),
        1,
        "the ledger must not be doubled by the replay"
    );

    // A DIFFERENT key on the same task is a genuinely new report.
    let mut second = report.clone();
    second["idempotency_key"] = json!("turn-2");
    e.token_add(&second).unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 2);
}

/// #208: `attribution/compute.rs`'s `self_reported` check runs BEFORE a later
/// `token.add`, so it protects the wrong direction — a self-report accepted
/// on a task the automated pipeline already banked (log-parse or otel)
/// silently doubles the ledger, with no warning and no way to remove either
/// row. D50: "one task never mixes channels." The daemon's real write path
/// (`token_attribute`) is what actually banks a measurement, so that is what
/// this seeds — a bare `token_add` of a non-self-report source (used
/// elsewhere in this suite to build fixtures) is deliberately NOT what the
/// guard keys on, or `export_import_round_trips_token_measurements`
/// could no longer construct a two-row fixture.
///
/// D188 narrows this refusal to a NON-high existing measurement: only a
/// HIGH-confidence bank is exempt (see the sibling test below), because only
/// that one is never outranked by the self-report it would otherwise
/// conflict with. A `medium` log-parse bank — an explicit path parsed with no
/// session correlation — still refuses exactly as before.
#[test]
fn a_self_report_after_a_non_high_attribution_is_still_refused() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": sid, "client": "claude-code", "session_id": "sess-1" }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": sid, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 7000, "output_tokens": 3000,
        "cache_read_tokens": 111_111, "cache_creation_tokens": 4242,
    }))
    .unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 1);

    let err = e
        .token_add(&json!({
            "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "medium",
            "input_tokens": 7000, "output_tokens": 3000, "cache_read_tokens": 111_111,
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(err.message.contains("log-parse"), "{}", err.message);
    // Four distinct counts, so a column read into the wrong slot of the
    // refusal text fails here.
    assert!(
        err.message
            .contains("(7000 in / 3000 out / 111111 cacheR / 4242 cacheW tokens)"),
        "{}",
        err.message
    );

    // The refusal wrote nothing: the ledger is not doubled.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 1);
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='self-report'"
        ),
        0
    );
}

/// D188: a HIGH-confidence bank — a located or session-verified transcript,
/// or OTLP — is never outranked by a self-report, so the self-report lands
/// beside it (kept for audit, D50's "rows are never rewritten") instead of
/// being refused. `task.list`'s roll-up counts only the higher tier.
#[test]
fn a_self_report_after_a_high_confidence_attribution_is_allowed_and_counted_once() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": sid, "client": "claude-code", "session_id": "sess-1" }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": sid, "source": "otel", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 7000, "output_tokens": 3000,
        "cache_read_tokens": 111_111,
    }))
    .unwrap();

    let r = e
        .token_add(&json!({
            "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "medium",
            "input_tokens": 1, "output_tokens": 1,
        }))
        .unwrap();
    assert!(r["measurement"]["id"].is_string());
    // Both rows are kept — the self-report is not silently rejected...
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 2);

    // ...but the roll-up counts only the HIGH tier, never both.
    let list = e
        .task_list(&json!({ "fields": ["short_id", "tokens"] }))
        .unwrap();
    let tokens = &list["tasks"][0]["tokens"];
    assert_eq!(
        tokens["input_tokens"], 7000,
        "the HIGH row, not 7000+1: {tokens}"
    );
    assert_eq!(tokens["output_tokens"], 3000, "{tokens}");
}

/// A count that arrives after completion (#602) goes through `token.add`, and
/// the reports carry it as its own figure: `tokens_unsplit` in the summary and
/// in the outcomes' `cost`.
#[test]
fn token_add_total_after_completion_reaches_summary_and_outcomes() {
    let e = engine();
    let sid = e
        .task_add(&json!({ "title": "t", "project": null }))
        .unwrap()["short_id"]
        .clone();
    dispatch(&e, "task.done", &json!({ "ref": sid })).unwrap();
    let r = e
        .token_add(&json!({
            "ref": sid, "tool": "claude-code", "source": "self-report",
            "confidence": "medium", "total_tokens": 37898
        }))
        .unwrap();
    assert_eq!(r["measurement"]["total_tokens"], 37898);

    let s = dispatch(
        &e,
        "report.summary",
        &json!({ "group_by": "status", "all": true, "metrics": ["tokens_unsplit", "tokens_in"] }),
    )
    .unwrap();
    let done = s["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["status"] == "done")
        .expect("a done group");
    assert_eq!(done["tokens_unsplit"], 37898, "{s}");
    assert_eq!(done["tokens_in"], 0, "never folded into input: {s}");

    let o = dispatch(&e, "report.outcomes", &json!({ "metrics": ["cost"] })).unwrap();
    let cost = &o["groups"][0]["cost"];
    assert_eq!(cost["tokens_unsplit"], 37898, "{o}");
    assert_eq!(cost["tokens_in"], 0, "{o}");
    assert_eq!(
        cost["n"], 1,
        "a total-only measurement is an observation: {o}"
    );
}

/// `token.add` named its missing required fields one per call, so a caller
/// building the envelope by hand learned them one failed round trip at a time.
#[test]
fn token_add_names_every_missing_required_field_at_once() {
    let e = engine();
    let err = e.token_add(&json!({})).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    for k in ["ref", "tool", "source", "confidence"] {
        assert!(err.message.contains(k), "{k} missing from: {}", err.message);
    }
    let err = e
        .token_add(&json!({ "ref": 1, "source": "self-report" }))
        .unwrap_err();
    assert!(
        err.message.contains("tool") && err.message.contains("confidence"),
        "{}",
        err.message
    );
}
