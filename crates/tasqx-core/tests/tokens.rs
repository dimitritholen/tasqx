//! Per-task AI token accounting (DESIGN.md §10, #11-#13):
//! the `token.add` mutation, its read surfaces (task.get, export), the D12
//! round trip, and the no-rev-bump rule that keeps async attribution from
//! breaking a client's `expected_rev`.

mod common;

use common::{count, engine};
use serde_json::json;
use tasqx_core::test_support::otlp_ingest;
use tasqx_core::{dispatch, Engine, ErrorCode};

/// A `done` event payload carrying a transcript path, serialised rather than
/// formatted.
///
/// These tests rewrite event payloads directly to pin field-observed instants
/// the engine would otherwise stamp with wall-clock time. The payload has to be
/// built with [`serde_json`] and not with `format!`: a transcript path is an OS
/// path, and on Windows it is `C:\Users\…`, whose backslashes are invalid JSON
/// escapes. A hand-written string is then well-formed on Linux and malformed on
/// Windows — where it does not error, it simply fails to parse into an
/// attributable completion, so the test reports a count of zero and looks like a
/// logic bug in the engine. Twelve tests failed that way and
/// `test (windows-latest)` stayed red for a week.
fn done_payload(completed: &str, transcript_path: &str) -> String {
    json!({
        "completed": completed,
        "client": "claude-code",
        "transcript_path": transcript_path,
    })
    .to_string()
}

fn pending_entries(e: &Engine) -> Vec<tasqx_core::test_support::PendingAttribution> {
    tasqx_core::test_support::pending_with_sessions(e)
        .unwrap()
        .into_iter()
        .filter(|(_, _, sessions)| sessions.is_empty())
        .map(|(pa, _, _)| pa)
        .collect()
}

fn compute_attribution(
    pa: &tasqx_core::test_support::PendingAttribution,
    now: jiff::Timestamp,
) -> Result<tasqx_core::test_support::AttributionResult, tasqx_core::ApiError> {
    tasqx_core::test_support::compute_attribution_sessions(pa, &[], &[], now)
}
// ---- token.add ----------------------------------------------------------------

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

/// #208: `attribution.rs`'s `self_reported` check runs BEFORE a later
/// `token.add`, so it protects the wrong direction — a self-report accepted
/// on a task the automated pipeline already banked (log-parse or otel)
/// silently doubles the ledger, with no warning and no way to remove either
/// row. D50: "one task never mixes channels." The daemon's real write path
/// (`token_attribute`) is what actually banks a measurement, so that is what
/// this seeds — a bare `token_add` of a non-self-report source (used
/// elsewhere in this file to build fixtures) is deliberately NOT what the
/// guard keys on, or `export_import_round_trips_token_measurements` above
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

// ---- token.remove (#210) --------------------------------------------------------

/// #210's only coverage before this was the response-shape case in
/// `conformance.rs`, which freezes the JSON's SHAPE and nothing about its
/// truth: changing `DELETE FROM token_usage WHERE id = ?1` to `... AND 0` — a
/// delete that matches nothing — still answers the identical `removed` object
/// and passes conformance untouched. The row must actually leave the table,
/// a sibling measurement must survive untouched, `task.get` must stop
/// counting the gone row, and the event must carry the FULL measurement (not
/// just its id) so an operator who removed the wrong one can rebuild it with
/// `token.add`.
#[test]
fn token_remove_deletes_exactly_that_row_and_the_event_carries_it() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let first = e
        .token_add(&json!({
            "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "medium",
            "input_tokens": 100, "output_tokens": 10,
            "cache_read_tokens": 5, "cache_creation_tokens": 1,
        }))
        .unwrap()["measurement"]
        .clone();
    let second = e
        .token_add(&json!({
            "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "medium",
            "input_tokens": 200, "output_tokens": 20,
            "cache_read_tokens": 7, "cache_creation_tokens": 2,
        }))
        .unwrap()["measurement"]
        .clone();
    let before = e.task_get(&json!({ "ref": sid })).unwrap();

    let r = e
        .token_remove(&json!({ "measurement_id": first["id"].clone() }))
        .unwrap();
    assert_eq!(
        r["removed"], first,
        "the response must echo the exact measurement that was removed"
    );
    assert_eq!(r["short_id"], sid);

    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM token_usage"),
        1,
        "the removed row must leave token_usage and the sibling must survive"
    );

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    let toks = got["tokens"].as_array().unwrap();
    assert_eq!(
        toks.len(),
        1,
        "task.get must stop counting the removed measurement"
    );
    assert_eq!(
        toks[0]["id"], second["id"],
        "the surviving measurement must be the one never removed"
    );
    assert_eq!(
        got["_rev"], before["_rev"],
        "token.remove writes no task update and must not bump rev"
    );

    let payload = event_payload(&e, "token.remove");
    assert_eq!(
        payload["removed"], first,
        "the event must carry the full measurement, not just its id, so an \
         operator can rebuild it with token.add"
    );
}

/// A wrong id is the same `not_found` contract every other by-id lookup in
/// this engine answers, and the refusal must not have touched the live row
/// count or minted a stray event.
#[test]
fn token_remove_refuses_an_unknown_id_and_writes_nothing() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "self-report", "confidence": "medium",
        "input_tokens": 100,
    }))
    .unwrap();
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .token_remove(&json!({ "measurement_id": "no-such-id" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(err.message.contains("no-such-id"), "{}", err.message);

    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM token_usage"),
        1,
        "a refused removal must not touch the live row"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a refused removal must write no event"
    );
}

// ---- export / import (D12) ------------------------------------------------------

#[test]
fn export_import_round_trips_token_measurements() {
    let a = engine();
    let with = a.task_add(&json!({ "title": "with tokens" })).unwrap();
    let without = a.task_add(&json!({ "title": "without" })).unwrap();
    for (source, confidence, n) in [("log-parse", "high", 100), ("self-report", "medium", 7)] {
        a.token_add(&json!({
            "ref": with["short_id"].clone(),
            "tool": "claude-code",
            "source": source,
            "confidence": confidence,
            "input_tokens": n,
            "output_tokens": n * 2,
        }))
        .unwrap();
    }

    let doc = a.store_export(&json!({})).unwrap();
    let tasks = doc["tasks"].as_array().unwrap();
    let exported_with = tasks
        .iter()
        .find(|t| t["id"] == with["id"])
        .expect("exported");
    let exported_without = tasks
        .iter()
        .find(|t| t["id"] == without["id"])
        .expect("exported");
    assert_eq!(exported_with["tokens"].as_array().unwrap().len(), 2);
    // Absent, not `[]`: the export shape of a store that never recorded a
    // token stays byte-identical (the status_unrecognized precedent).
    assert!(
        exported_without.get("tokens").is_none(),
        "a task with no measurements must not grow a tokens key: {exported_without}"
    );

    // Restore into a fresh store; the re-export is the identity check.
    let b = engine();
    b.store_import(&doc).unwrap();
    let redoc = b.store_export(&json!({})).unwrap();
    assert_eq!(
        doc["tasks"], redoc["tasks"],
        "export -> import -> export must be identity, measurements included"
    );

    // And the measurements are live data, not just export baggage.
    let got = b
        .task_get(&json!({ "ref": with["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["tokens"].as_array().unwrap().len(), 2);
}

#[test]
fn import_refuses_a_bad_measurement_naming_the_task_and_field() {
    let e = engine();
    let err = e
        .store_import(&json!({
            "tasks": [{
                "id": "t1", "short_id": 1, "title": "A",
                "tokens": [{ "tool": "x", "source": "vibes", "confidence": "high" }]
            }]
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("task t1"), "{}", err.message);
    assert!(err.message.contains("vibes"), "{}", err.message);

    // An unknown key inside a measurement object is refused too (D34).
    let err = e
        .store_import(&json!({
            "tasks": [{
                "id": "t1", "short_id": 1, "title": "A",
                "tokens": [{ "tool": "x", "source": "otel", "confidence": "high",
                             "cost_usd": 1.5 }]
            }]
        }))
        .unwrap_err();
    assert!(err.message.contains("cost_usd"), "{}", err.message);

    // Refused documents write nothing.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), 0);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
}

/// Import replaces child rows wholesale (the annotations rule): re-importing a
/// task without a `tokens` key clears what the store held for it.
#[test]
fn import_replaces_measurements_wholesale() {
    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap();
    e.token_add(&json!({
        "ref": t["short_id"].clone(), "tool": "x", "source": "otel", "confidence": "high",
        "input_tokens": 1
    }))
    .unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 1);

    e.store_import(&json!({
        "tasks": [{ "id": t["id"].clone(), "short_id": t["short_id"].clone(), "title": "t" }]
    }))
    .unwrap();
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM token_usage"),
        0,
        "the payload's task object is authoritative about its child rows"
    );
}

// ---- #12 correlation metadata ---------------------------------------------------

/// The one payload of the given event op, parsed. Events are the durable
/// correlation record, so the payload IS the read surface under test.
fn event_payload(e: &Engine, op: &str) -> serde_json::Value {
    let raw: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = ?1 ORDER BY id DESC LIMIT 1",
            [op],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

/// [`event_payload`]'s per-entity counterpart: the newest event of `op` for
/// ONE entity, parsed — for fixtures with more than one task in play, where
/// `event_payload`'s bare `op` filter could read another task's event.
fn event_payload_for(e: &Engine, entity_id: &str, op: &str) -> serde_json::Value {
    let raw: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE entity_id = ?1 AND op = ?2 \
             ORDER BY rowid DESC LIMIT 1",
            (entity_id, op),
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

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

// ---- D50 refusal, end to end (#79 / ATTACK 3) -----------------------------------

/// The #79 mechanism, driven through the real store and the real attribution
/// pipeline (`pending_attributions_located` → `compute_attribution` → `attribute_one`),
/// in the exact shape of `attack78.sh` ATTACK 3: task X is completed WITHOUT
/// ever being started (its window falls back to `tasks.created`), task Y is
/// started and completed entirely inside X's span, both name the same
/// transcript, and that transcript holds ONE 1000/2000 usage line inside Y's
/// window. Before D50 both windows summed the same line at full confidence —
/// ~1.5M tokens were double-counted in the live store this way. Under the
/// refusal rule the sample is contested and banked for NO ONE while both tasks
/// are unresolved: the store must never end with the same spend on two tasks.
#[test]
fn one_spend_is_never_billed_to_two_tasks() {
    use tasqx_core::test_support::attribute_one;

    let dir = std::env::temp_dir().join(format!(
        "tasqx-attack3-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join("sess-1.jsonl");
    // The one spend: a single usage line inside Y's window (and therefore
    // inside X's superset window too).
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let x = e.task_add(&json!({ "title": "X" })).unwrap()["short_id"].clone();
    let y = e.task_add(&json!({ "title": "Y" })).unwrap()["short_id"].clone();
    // Y is started; X never is — X's window_start falls back to `created`.
    e.task_start(&json!({ "ref": y })).unwrap();
    e.task_done(&json!({ "ref": y, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.task_done(&json!({ "ref": x, "client": "claude-code", "transcript_path": path }))
        .unwrap();

    // Pin the field-observed instants (engine timestamps are wall-clock):
    // X spans [09:40:00, 10:01:44], Y spans [09:46:53, 09:49:37] ⊂ X.
    let task_id = |sid: &serde_json::Value| -> String {
        e.conn()
            .query_row(
                "SELECT id FROM tasks WHERE short_id = ?1",
                [sid.as_i64().unwrap()],
                |r| r.get(0),
            )
            .unwrap()
    };
    let (x_id, y_id) = (task_id(&x), task_id(&y));
    e.conn()
        .execute(
            "UPDATE tasks SET created = '2026-07-25T09:40:00Z' WHERE id = ?1",
            [&x_id],
        )
        .unwrap();
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T09:46:53Z"}"#, &y_id),
        )
        .unwrap();
    for (id, completed) in [
        (&x_id, "2026-07-25T10:01:44Z"),
        (&y_id, "2026-07-25T09:49:37Z"),
    ] {
        e.conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
                (
                    // Built by the serializer, not by `format!`. A hand-written
                    // JSON string with an OS path interpolated into it is
                    // well-formed on Linux and NOT on Windows, where the path is
                    // `C:\Users\…` and `\U`/`\A`/`\T` are invalid escapes: the
                    // payload then fails to parse, the completion never becomes
                    // a pending attribution, and the assertion reports "0"
                    // against a test that looks entirely correct. That is what
                    // held `test (windows-latest)` red across twelve tests.
                    done_payload(completed, &path),
                    id,
                ),
            )
            .unwrap();
    }

    // One attribution pass, minutes after the completions (well inside the
    // give-up deadline), exactly as the daemon's tick drives it.
    let pending = pending_entries(&e);
    assert_eq!(pending.len(), 2, "both completions are pending");
    let now: jiff::Timestamp = "2026-07-25T10:05:00Z".parse().unwrap();
    for pa in &pending {
        match compute_attribution(pa, now) {
            Ok(r) => {
                attribute_one(&e, pa, &r).unwrap();
            }
            // The refusal: while both windows claim the sample, the task stays
            // transient with the distinct contested message.
            Err(err) => assert!(
                err.message.contains("contested"),
                "expected the contested transient, got: {}",
                err.message
            ),
        }
    }

    // The invariant #79 violated: the same spend must never sit on two tasks.
    let log_parse_rows = count(
        &e,
        "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'",
    );
    assert!(
        log_parse_rows <= 1,
        "one usage line produced {log_parse_rows} log-parse measurements"
    );
    let distinct_tasks = count(
        &e,
        "SELECT COUNT(DISTINCT task_id) FROM token_usage WHERE source='log-parse'",
    );
    assert_eq!(
        distinct_tasks, log_parse_rows,
        "a banked spend belongs to exactly one task"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// #207: `foreign_windows` was built only from CLOSED `done` events, so a
/// still-ACTIVE neighbour over the same session was invisible to the contest
/// check. `start parent / start child --keep / done child` (the ordinary shape
/// of agent work on a ticket with sub-tasks) let the child bank the whole
/// contested spend at `confidence: high` while the parent was still running —
/// exactly the double-attribution class D50 exists to end, just reached from
/// the other side: the parent has not left the pending queue, but its window
/// still contests, because a window with no end yet is not a window that
/// cannot contest.
#[test]
fn a_still_active_neighbour_contests_a_shared_session_window() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    // Session-keyed with no `transcript_path`: should the OTLP sample ever
    // miss the window, `compute_attribution` falls through to a root scan, so
    // it runs under an isolated, empty HOME — never the developer's real one.
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch_dir("still-active-neighbour");

    let e = engine();
    let parent = e.task_add(&json!({ "title": "parent" })).unwrap()["short_id"].clone();
    let child = e.task_add(&json!({ "title": "child" })).unwrap()["short_id"].clone();

    // Nested intervals over ONE session — parent never stops.
    e.task_start(&json!({ "ref": parent, "session_id": "sess-ov", "keep": true }))
        .unwrap();
    e.task_start(&json!({ "ref": child, "session_id": "sess-ov", "keep": true }))
        .unwrap();

    // One OTLP sample landing inside both windows: the parent's window has no
    // end yet, because it is still active.
    otlp_ingest(
        &e,
        &[OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-ov".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-25T10:15:00Z".into(),
                model: None,
                input_tokens: 5000,
                output_tokens: 9000,
                cache_read_tokens: 222_222,
                cache_creation_tokens: 0,
            },
        }],
    )
    .unwrap();

    // Only the child finishes; the parent is still active.
    e.task_done(&json!({ "ref": child, "client": "claude-code", "session_id": "sess-ov" }))
        .unwrap();

    // Pin the field-observed instants (engine timestamps are wall-clock): the
    // parent opened at 09:50, the child spans [10:00, 10:30], the sample sits
    // at 10:15. The parent's open window still ends at the engine's `now`,
    // which every clock this test can run under is past 2026-07-25.
    let (parent_id, child_id) = (task_uuid(&e, &parent), task_uuid(&e, &child));
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (
                json!({ "interval_started": "2026-07-25T09:50:00Z", "session_id": "sess-ov" })
                    .to_string(),
                &parent_id,
            ),
        )
        .unwrap();
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &child_id),
        )
        .unwrap();
    pin_done_session(&e, &child_id, "2026-07-25T10:30:00Z", "sess-ov");

    let pending = pending_entries(&e);
    let pa = pending
        .iter()
        .find(|p| p.short_id == child.as_i64().unwrap())
        .expect("the completed child is pending attribution");

    // The parent shares the session and is still running: its window must
    // show up as foreign even though it never emitted a `done`.
    assert!(
        !pa.foreign_windows.is_empty(),
        "an active neighbour over the same session must contest, but foreign_windows is empty"
    );

    // End to end: the child must NOT bank the contested spend while the
    // parent is still active — it must stay transient, exactly like two
    // completed overlapping windows do.
    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    match with_isolated_home(&dir, || compute_attribution(pa, now)) {
        Ok(r) => panic!(
            "child banked a contested spend while its still-active parent shares \
             the session: {r:?}"
        ),
        Err(err) => assert!(
            err.message.contains("contested"),
            "expected the contested transient, got: {}",
            err.message
        ),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// A wrong-typed `sample_ids` is a caller error, not an absent value.
///
/// It read through `p.get("sample_ids").and_then(Value::as_array)`, which
/// answers `None` for both, and the array branch then dropped non-string
/// entries with `filter_map(as_str)`. So `"msg-1"` instead of `["msg-1"]`, or
/// one stray number in the array, banked the measurement with fewer ids than
/// the caller sent — at `ok: true`. The ids exist precisely so a later tick can
/// refuse a re-emitted sample by identity; ids lost on the way in take that
/// refusal with them, and no reader can tell "the parser had none" from "the
/// caller sent them wrong". D32: present + wrong type is `bad_request`, absent
/// keeps the default.
#[test]
fn token_attribute_refuses_a_wrong_typed_sample_ids() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let attribute = |ids: serde_json::Value| {
        e.token_attribute(&json!({
            "ref": sid, "source": "log-parse", "tool": "claude-code",
            "confidence": "medium", "input_tokens": 10, "sample_ids": ids,
        }))
    };

    for (shape, ids) in [
        ("a bare string where an array belongs", json!("msg-1")),
        ("a number among the ids", json!(["msg-1", 7])),
    ] {
        let err = attribute(ids).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{shape}");
        assert!(
            err.message.contains("sample_ids"),
            "{shape}: the refusal must name the param the caller got wrong, \
             not leave them guessing: {}",
            err.message
        );
    }

    // A refusal writes nothing — the measurement must not land with the ids
    // quietly missing, which is the outcome this replaces.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);

    // Absent is still absent: the parsers that have no ids must keep working.
    assert!(e
        .token_attribute(&json!({
            "ref": sid, "source": "log-parse", "tool": "codex",
            "confidence": "medium", "input_tokens": 10,
        }))
        .is_ok());
}

/// The `sample_ids` array lands verbatim in the event log and is re-parsed on
/// every pending build, so an unbounded one is a permanent per-tick tax. No
/// real transcript window approaches thousands of samples (the store's biggest
/// banked window held 41), so more than 4096 ids is a caller error, refused
/// before anything is written.
#[test]
fn token_attribute_refuses_an_oversized_sample_ids_array() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let ids: Vec<String> = (0..4097).map(|i| format!("msg-{i}")).collect();

    let err = e
        .token_attribute(&json!({
            "ref": sid, "source": "log-parse", "tool": "claude-code",
            "confidence": "medium", "input_tokens": 10, "sample_ids": ids,
        }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("sample_ids"), "{}", err.message);
    assert!(err.message.contains("4096"), "{}", err.message);

    // A refusal writes nothing: no measurement, no marker.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM events WHERE op='tokens.attributed'"
        ),
        0
    );

    // Exactly the cap is accepted — the bound refuses, it does not truncate.
    let ids: Vec<String> = (0..4096).map(|i| format!("msg-{i}")).collect();
    assert!(e
        .token_attribute(&json!({
            "ref": sid, "source": "log-parse", "tool": "claude-code",
            "confidence": "medium", "input_tokens": 10, "sample_ids": ids,
        }))
        .unwrap());
}

// ---- OTLP buffer (#18) --------------------------------------------------------

/// Buffered OTLP samples (#18) are raw telemetry, not attributed to any task:
/// they must write NO task event and NO measurement row, only `otlp_samples`.
#[test]
fn otlp_ingest_buffers_samples_without_task_events_or_measurements() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    let e = engine();
    let n = otlp_ingest(
        &e,
        &[
            OtlpSample {
                tool: "claude-code".into(),
                session_id: Some("sess-1".into()),
                sample: UsageSample {
                    id: None,
                    ts: "2026-07-24T10:00:00Z".into(),
                    model: Some("claude-opus-4-8".into()),
                    input_tokens: 10,
                    output_tokens: 20,
                    cache_read_tokens: 3,
                    cache_creation_tokens: 1,
                },
            },
            OtlpSample {
                tool: "codex".into(),
                session_id: Some("sess-2".into()),
                sample: UsageSample {
                    id: None,
                    ts: "2026-07-24T10:05:00Z".into(),
                    model: None,
                    input_tokens: 5,
                    output_tokens: 6,
                    cache_read_tokens: 0,
                    cache_creation_tokens: 0,
                },
            },
        ],
    )
    .unwrap();
    assert_eq!(n, 2);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 2);
    // Raw telemetry is not a task mutation: no events, no measurements.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 0);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
    // The row was stored with its four separate counts and its tool.
    let cache_read: i64 = e
        .conn()
        .query_row(
            "SELECT cache_read_tokens FROM otlp_samples WHERE session_id = 'sess-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cache_read, 3);
    let tool: String = e
        .conn()
        .query_row(
            "SELECT tool FROM otlp_samples WHERE session_id = 'sess-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tool, "claude-code");
}

/// Retention prune runs inside every ingest: a row older than the window is
/// dropped when a fresh sample arrives, so the buffer cannot grow unbounded.
#[test]
fn otlp_ingest_prunes_samples_past_the_retention_window() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    let e = engine();
    // 29 and 31 days, spelled out here rather than derived from
    // `OTLP_RETENTION_SECS`. Deriving them (`now - (RETENTION - 1h)`) would move
    // the seeds and the cutoff together, so shrinking the constant from 30 days
    // to 1 would leave this green — which is exactly the state this test was in
    // when it seeded a row dated 2000-01-01: any window from seconds to
    // millennia pruned that row, so it proved a DELETE ran and nothing about
    // WHEN. The pair pins the window's MAGNITUDE. It deliberately does not pin
    // `<` vs `<=`: the cutoff comes from `clock::now()` inside the ingest,
    // so a row landing exactly on it is a race no deterministic test can seed.
    // The seeds read that same clock, so a `TASQX_NOW` pin moves both together
    // and a real clock step has a day of margin either side (#94).
    let day = jiff::SignedDuration::from_hours(24);
    let keep = (tasqx_core::clock::now() - day * 29).to_string();
    let prune = (tasqx_core::clock::now() - day * 31).to_string();
    for (id, created) in [("young", &keep), ("old", &prune)] {
        e.conn()
            .execute(
                "INSERT INTO otlp_samples (id, session_id, tool, ts, created) \
                 VALUES (?1, 'sess-old', 'codex', ?2, ?2)",
                rusqlite::params![id, created],
            )
            .unwrap();
    }
    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 2);

    // A fresh ingest triggers the opportunistic prune of the stale row.
    otlp_ingest(
        &e,
        &[OtlpSample {
            tool: "codex".into(),
            session_id: Some("sess-new".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-24T10:00:00Z".into(),
                model: None,
                input_tokens: 1,
                output_tokens: 1,
                cache_read_tokens: 0,
                cache_creation_tokens: 0,
            },
        }],
    )
    .unwrap();
    // Both halves, and both are load-bearing. Asserting only the prune would
    // stay green if the window shrank to nothing and took every row with it;
    // asserting only the survivor would stay green if the prune never ran.
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM otlp_samples WHERE id = 'old'"),
        0,
        "a row 31 days old is past the retention window and must be pruned"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM otlp_samples WHERE id = 'young'"),
        1,
        "a row 29 days old is inside the window and must survive"
    );
    // The ingest's own row, plus the survivor.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 2);
}

/// #221: an OTLP exporter retries by design — the module's own header notes
/// `/v1/metrics` answers 200 "so an exporter configured for both does not
/// retry-storm" — but a retried `/v1/logs` export landed as a fresh row every
/// time, because the row's id was minted at ingest rather than derived from
/// the record's own identity. Two POSTs of the byte-identical export must
/// leave exactly one row.
#[test]
fn a_replayed_otlp_export_does_not_duplicate_the_sample() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    let e = engine();
    let sample = OtlpSample {
        tool: "claude-code".into(),
        session_id: Some("sess-replay".into()),
        sample: UsageSample {
            id: None,
            ts: "2026-09-09T11:41:13.472910080Z".into(),
            model: None,
            input_tokens: 1500,
            output_tokens: 2500,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
        },
    };

    let n1 = otlp_ingest(&e, std::slice::from_ref(&sample)).unwrap();
    assert_eq!(n1, 1, "the first export inserts one row");
    let n2 = otlp_ingest(&e, &[sample]).unwrap();
    assert_eq!(n2, 0, "an identical replay must insert nothing new");

    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 1);
}

/// `natural_key`'s comment (engine/tokens.rs, above `otlp_ingest`'s id
/// derivation) names exactly which fields fold two exports into one row and
/// which do not, and nothing exercised either claim: a bug that dropped
/// `cache_read_tokens` (or any other field) from the key would collide two
/// genuinely different spends into the same row, silently discarding one —
/// and a bug that put `model` INTO the key would treat the same physical
/// request as two spends the moment a provider relabelled its model string
/// mid-stream. Each key field gets its own clone that changes only that one
/// count or identity, and must mint a new row; `model` gets the opposite
/// proof.
#[test]
fn otlp_samples_that_differ_in_any_one_count_or_key_field_are_distinct_rows() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    fn base() -> OtlpSample {
        OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-key".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-09-09T11:41:13Z".into(),
                model: Some("m".into()),
                input_tokens: 1500,
                output_tokens: 2500,
                cache_read_tokens: 100,
                cache_creation_tokens: 200,
            },
        }
    }

    let e = engine();
    assert_eq!(
        otlp_ingest(&e, &[base()]).unwrap(),
        1,
        "the base sample inserts one row"
    );

    let variants: Vec<(&str, OtlpSample)> = vec![
        ("session_id", {
            let mut s = base();
            s.session_id = Some("sess-other".into());
            s
        }),
        ("tool", {
            let mut s = base();
            s.tool = "codex".into();
            s
        }),
        ("ts", {
            let mut s = base();
            s.sample.ts = "2026-09-09T11:41:14Z".into();
            s
        }),
        ("input_tokens", {
            let mut s = base();
            s.sample.input_tokens = 1501;
            s
        }),
        ("output_tokens", {
            let mut s = base();
            s.sample.output_tokens = 2501;
            s
        }),
        ("cache_read_tokens", {
            let mut s = base();
            s.sample.cache_read_tokens = 101;
            s
        }),
        ("cache_creation_tokens", {
            let mut s = base();
            s.sample.cache_creation_tokens = 201;
            s
        }),
    ];
    for (field, sample) in variants {
        let n = otlp_ingest(&e, &[sample]).unwrap();
        assert_eq!(
            n, 1,
            "a sample differing only in {field} must insert a new row"
        );
    }

    // model is documented as excluded from the key (see the comment above
    // `natural_key` in engine/tokens.rs): a clone that differs ONLY in model
    // must collide with the base row, not mint a ninth.
    let mut model_only = base();
    model_only.sample.model = Some("a-different-model".into());
    let n = otlp_ingest(&e, &[model_only]).unwrap();
    assert_eq!(n, 0, "model must not be part of the natural key");

    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 8);
}

// ---- tokens.recompute (D50 Decision 3: one-shot history repair) -----------------

use std::path::PathBuf;

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-recompute-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn task_uuid(e: &Engine, sid: &serde_json::Value) -> String {
    e.conn()
        .query_row(
            "SELECT id FROM tasks WHERE short_id = ?1",
            [sid.as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap()
}

/// Pin every `done` payload of one task to a fixed completion instant and
/// transcript path — the seeded shape of pre-D50 history (engine timestamps
/// are wall-clock, so field-observed windows must be written in afterwards).
fn pin_done(e: &Engine, task_uuid: &str, completed: &str, path: &str) {
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
            (done_payload(completed, path), task_uuid),
        )
        .unwrap();
}

/// [`pin_done`]'s `session_id` counterpart, for fixtures whose attribution
/// keys off a live session rather than a transcript path.
fn pin_done_session(e: &Engine, task_uuid: &str, completed: &str, session_id: &str) {
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
            (
                json!({
                    "completed": completed,
                    "client": "claude-code",
                    "session_id": session_id,
                })
                .to_string(),
                task_uuid,
            ),
        )
        .unwrap();
}

fn pin_created(e: &Engine, task_uuid: &str, created: &str) {
    e.conn()
        .execute(
            "UPDATE tasks SET created = ?1 WHERE id = ?2",
            (created, task_uuid),
        )
        .unwrap();
}

/// The four-bucket object the recompute report speaks.
fn b4c(input: i64, output: i64, cache_read: i64, cache_creation: i64) -> serde_json::Value {
    json!({
        "input_tokens": input,
        "output_tokens": output,
        "cache_read_tokens": cache_read,
        "cache_creation_tokens": cache_creation,
    })
}

/// The cache-free shorthand: the shape every input/output-only fixture below
/// expects. Spelled through [`b4c`] so a fixture that DOES spend cache cannot
/// be asserted against a hard-coded pair of zeros by accident.
fn b4(input: i64, output: i64) -> serde_json::Value {
    b4c(input, output, 0, 0)
}

/// The four counts stored in `token_usage`, for whatever row `where_sql`
/// matches, in [`b4c`]'s shape — so a test that reads the row back and one
/// that reads the report's own figure compare like for like.
fn stored_buckets(e: &Engine, where_sql: &str, params: impl rusqlite::Params) -> serde_json::Value {
    let (input, output, cache_read, cache_creation): (i64, i64, i64, i64) = e
        .conn()
        .query_row(
            &format!(
                "SELECT input_tokens, output_tokens, cache_read_tokens, cache_creation_tokens \
                 FROM token_usage WHERE {where_sql}"
            ),
            params,
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    b4c(input, output, cache_read, cache_creation)
}

/// #213: attribution hard-coded `model: None` at the write call site for every
/// automated measurement, even when the transcript it just parsed carried a
/// model on every consumed sample — the one field that can ever turn four
/// counts into money, thrown away at the moment it was available.
#[test]
fn a_log_parse_measurement_that_agrees_on_a_model_records_it() {
    use tasqx_core::test_support::attribute_one;

    let dir = scratch_dir("model-log-parse");
    let transcript = dir.join("sess-model.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m1","model":"claude-opus-4-8","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid })).unwrap();
    e.task_done(&json!({ "ref": sid, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let id = task_uuid(&e, &sid);
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    pin_done(&e, &id, "2026-07-25T10:30:00Z", &path);

    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    let pending = pending_entries(&e);
    let pa = pending
        .iter()
        .find(|p| p.task_id == id)
        .expect("the completed task is pending attribution");
    let r = compute_attribution(pa, now).unwrap();
    assert!(r.found, "the live bank must succeed");
    attribute_one(&e, pa, &r).unwrap();

    let model: Option<String> = e
        .conn()
        .query_row(
            "SELECT model FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        model.as_deref(),
        Some("claude-opus-4-8"),
        "every consumed sample named the same model; it must survive onto the measurement"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The same defect, OTEL side: buffered telemetry carries a model per sample
/// (the OTLP receiver populates it), and the preferred-over-transcript branch
/// dropped it exactly the same way.
#[test]
fn an_otel_measurement_that_agrees_on_a_model_records_it() {
    use tasqx_core::test_support::attribute_one;
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    // Session-keyed with no `transcript_path`: a sample outside the window
    // falls through to a root scan, so even that path must find an empty HOME.
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch_dir("model-otel");

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid, "session_id": "sess-model-otel" }))
        .unwrap();

    otlp_ingest(
        &e,
        &[OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-model-otel".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-25T10:15:00Z".into(),
                model: Some("claude-opus-4-6".into()),
                input_tokens: 5000,
                output_tokens: 9000,
                cache_read_tokens: 111_111,
                cache_creation_tokens: 0,
            },
        }],
    )
    .unwrap();

    e.task_done(&json!({ "ref": sid, "client": "claude-code", "session_id": "sess-model-otel" }))
        .unwrap();

    // Pin the field-observed instants (engine timestamps are wall-clock): a
    // backward clock step between `task_start` and a wall-clock stamp dropped
    // the sample out of the window and fell through to the real `~/.claude`.
    let id = task_uuid(&e, &sid);
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    pin_done_session(&e, &id, "2026-07-25T10:30:00Z", "sess-model-otel");

    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    let pending = pending_entries(&e);
    let pa = pending
        .iter()
        .find(|p| p.short_id == sid.as_i64().unwrap())
        .expect("the completed task is pending attribution");
    let r = with_isolated_home(&dir, || compute_attribution(pa, now)).unwrap();
    assert!(r.found, "the OTLP-buffered spend must bank");
    assert_eq!(r.source, tasqx_core::tokens::SOURCE_OTEL);
    attribute_one(&e, pa, &r).unwrap();

    let model: Option<String> = e
        .conn()
        .query_row(
            "SELECT model FROM token_usage WHERE source = 'otel'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        model.as_deref(),
        Some("claude-opus-4-6"),
        "the buffered sample's model must survive onto the OTEL measurement"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `otlp_samples_for_session` reads its five numeric columns positionally
/// (`r.get::<_, i64>(5)`, `r.get::<_, i64>(6)`, …) with nothing to catch two
/// of those indices landing on the wrong field — `cache_read_tokens` and
/// `cache_creation_tokens` are both bare `i64`s, so a transposition compiles,
/// and every existing OTEL test used equal or zero values for the two,
/// leaving a swap invisible all the way through to the stored measurement.
/// Four DISTINCT counts, checked at both the buffered-sample read
/// (`pending_attributions_located`) and the banked measurement (`task.get`), close
/// that gap.
#[test]
fn an_otel_measurement_keeps_cache_read_and_cache_creation_in_their_own_columns() {
    use tasqx_core::test_support::attribute_one;
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    // Session-keyed with no `transcript_path`, like its sibling above.
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch_dir("cache-cols-otel");

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid, "session_id": "sess-cache-cols" }))
        .unwrap();

    otlp_ingest(
        &e,
        &[OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-cache-cols".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-25T10:15:00Z".into(),
                model: None,
                input_tokens: 5,
                output_tokens: 9,
                cache_read_tokens: 7,
                cache_creation_tokens: 11,
            },
        }],
    )
    .unwrap();

    e.task_done(&json!({ "ref": sid, "client": "claude-code", "session_id": "sess-cache-cols" }))
        .unwrap();

    // Pin the field-observed instants: engine timestamps are wall-clock, and a
    // backward clock step between `task_start`/`task_done` and this pinned
    // window would drop the sample and fall through to scanning the real
    // store's transcripts.
    let id = task_uuid(&e, &sid);
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    pin_done_session(&e, &id, "2026-07-25T10:30:00Z", "sess-cache-cols");

    let pending = pending_entries(&e);
    let pa = pending
        .iter()
        .find(|p| p.short_id == sid.as_i64().unwrap())
        .expect("the completed task is pending attribution");
    assert_eq!(
        pa.otel_samples.len(),
        1,
        "the buffered sample must be visible to the pending build"
    );
    let sample = &pa.otel_samples[0];
    assert_eq!(sample.input_tokens, 5);
    assert_eq!(sample.output_tokens, 9);
    assert_eq!(
        sample.cache_read_tokens, 7,
        "cache_read_tokens must read back from its own column"
    );
    assert_eq!(
        sample.cache_creation_tokens, 11,
        "cache_creation_tokens must read back from its own column, not cache_read's"
    );

    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    let r = with_isolated_home(&dir, || compute_attribution(pa, now)).unwrap();
    assert!(r.found, "the OTLP-buffered spend must bank");
    attribute_one(&e, pa, &r).unwrap();

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    let toks = got["tokens"].as_array().unwrap();
    assert_eq!(toks.len(), 1);
    let m = &toks[0];
    assert_eq!(m["source"], "otel");
    assert_eq!(m["input_tokens"], 5);
    assert_eq!(m["output_tokens"], 9);
    assert_eq!(
        m["cache_read_tokens"], 7,
        "the banked measurement must keep cache_read_tokens in its own field"
    );
    assert_eq!(
        m["cache_creation_tokens"], 11,
        "the banked measurement must keep cache_creation_tokens in its own field"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// One Claude Code transcript line carrying all four usage counts.
fn claude_line(
    ts: &str,
    id: &str,
    input: i64,
    output: i64,
    cache_read: i64,
    cache_creation: i64,
) -> String {
    json!({
        "timestamp": ts,
        "message": {
            "id": id,
            "usage": {
                "input_tokens": input,
                "output_tokens": output,
                // The wire names the Claude Code parser reads, which are
                // NOT the column names the store keeps them under.
                "cache_read_input_tokens": cache_read,
                "cache_creation_input_tokens": cache_creation,
            },
        },
    })
    .to_string()
}

/// The live store's `019f98a4` shape: Y's window is a strict subset of X's
/// over one transcript, and pre-D50 ticks banked the same 1000/2000 line on
/// BOTH tasks (X also caught line "b", which only its window covers). The
/// seeded markers carry NO sample_ids — the pre-upgrade marker shape whose
/// claims the recompute must rebuild and backfill.
fn seeded_double_count() -> (Engine, PathBuf, serde_json::Value, serde_json::Value) {
    seeded_double_count_with(0, 0, 0, 0)
}

/// The same shape, with a cache volume on each transcript line and in each
/// seeded marker. The four counts are line "a"'s and line "b"'s cache read and
/// cache creation; the markers are seeded with their sums, exactly as a
/// pre-D50 tick that summed the same lines would have banked them.
///
/// Built with [`serde_json`] rather than written out as a literal for the same
/// reason [`done_payload`] is: the lines now vary per caller, and a `format!`
/// of JSON is a quoting bug waiting to happen.
fn seeded_double_count_with(
    a_cache_read: i64,
    a_cache_creation: i64,
    b_cache_read: i64,
    b_cache_creation: i64,
) -> (Engine, PathBuf, serde_json::Value, serde_json::Value) {
    let dir = scratch_dir("pair");
    let transcript = dir.join("sess-1.jsonl");
    std::fs::write(
        &transcript,
        format!(
            "{}\n{}\n",
            claude_line(
                "2026-07-25T09:47:00.000Z",
                "a",
                1000,
                2000,
                a_cache_read,
                a_cache_creation
            ),
            claude_line(
                "2026-07-25T09:55:00.000Z",
                "b",
                500,
                600,
                b_cache_read,
                b_cache_creation
            ),
        ),
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let x = e.task_add(&json!({ "title": "X" })).unwrap()["short_id"].clone();
    let y = e.task_add(&json!({ "title": "Y" })).unwrap()["short_id"].clone();
    // Y is started; X never is — X's window_start falls back to `created`.
    e.task_start(&json!({ "ref": y })).unwrap();
    e.task_done(&json!({ "ref": y, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.task_done(&json!({ "ref": x, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let (x_id, y_id) = (task_uuid(&e, &x), task_uuid(&e, &y));
    pin_created(&e, &x_id, "2026-07-25T09:40:00Z");
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T09:46:53Z"}"#, &y_id),
        )
        .unwrap();
    pin_done(&e, &x_id, "2026-07-25T10:01:44Z", &path);
    pin_done(&e, &y_id, "2026-07-25T09:49:37Z", &path);

    // The pre-D50 double-count, X banked first: both windows summed line "a"
    // at full value, neither marker carries sample_ids.
    e.token_attribute(&json!({
        "ref": x, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 2, "input_tokens": 1500, "output_tokens": 2600,
        "cache_read_tokens": a_cache_read + b_cache_read,
        "cache_creation_tokens": a_cache_creation + b_cache_creation,
    }))
    .unwrap();
    e.token_attribute(&json!({
        "ref": y, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
        "cache_read_tokens": a_cache_read, "cache_creation_tokens": a_cache_creation,
    }))
    .unwrap();
    (e, dir, x, y)
}

#[test]
fn recompute_dry_run_reports_the_delta_and_writes_nothing() {
    let (e, dir, x, y) = seeded_double_count();
    let rows_before = count(&e, "SELECT COUNT(*) FROM token_usage");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    // No params at all: dry-run is the DEFAULT — the safe direction for the
    // one verb in the API built to delete measurement rows.
    let r = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    assert_eq!(r["dry_run"], true, "{r}");

    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2, "{r}");
    // Deterministic order: ascending original marker rowid — X banked first.
    assert_eq!(tasks[0]["task"], x);
    assert_eq!(tasks[1]["task"], y);
    assert_eq!(tasks[0]["action"], "recomputed");
    assert_eq!(tasks[0]["before"], b4(1500, 2600));
    assert_eq!(
        tasks[0]["after"],
        b4(500, 600),
        "X keeps only the uncontested line"
    );
    assert_eq!(tasks[1]["action"], "recomputed");
    assert_eq!(tasks[1]["before"], b4(1000, 2000));
    assert_eq!(
        tasks[1]["after"],
        b4(0, 0),
        "the subset window loses everything"
    );
    assert_eq!(r["totals"], json!({ "before": 7100, "after": 1100 }));

    // Dry-run writes NOTHING: same rows, same events.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), rows_before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);

    // And because nothing was written, a second dry-run reports the SAME delta.
    let again = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    assert_eq!(again, r);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recompute_removes_the_double_counted_subset_window() {
    // Held for the whole test: the third pass below turns Y into a `locate`
    // candidate (#819 — no log-parse row survives, and Y's client maps to
    // Claude Code), so it must run under an isolated HOME like every other
    // locate test, never the real one.
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (e, dir, x, y) = seeded_double_count();

    let dry = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    assert_eq!(r["dry_run"], false);
    // Apply performs exactly the plan the dry-run printed.
    assert_eq!(r["tasks"], dry["tasks"]);
    assert_eq!(r["totals"], dry["totals"]);

    // The subset window (Y) lost its rows; the superset (X) keeps only the
    // uncontested remainder.
    let (x_id, y_id) = (task_uuid(&e, &x), task_uuid(&e, &y));
    let x_rows = count(
        &e,
        &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{x_id}' AND source='log-parse'"),
    );
    assert_eq!(x_rows, 1);
    let (input, output, confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&x_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((input, output), (500, 600));
    assert_eq!(confidence, "medium");
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{y_id}' AND source='log-parse'"
            )
        ),
        0
    );

    // The NEW marker backfills the sample ids the surviving measurement
    // consumed; the pre-upgrade marker stays in the append-only log.
    let markers_of_x = count(
        &e,
        &format!("SELECT COUNT(*) FROM events WHERE entity_id='{x_id}' AND op='tokens.attributed'"),
    );
    assert_eq!(
        markers_of_x, 2,
        "old marker kept as provenance, new one added"
    );
    let v = event_payload_for(&e, &x_id, "tokens.attributed");
    assert_eq!(v["sample_ids"], json!(["b"]), "{v}");

    // A third pass over the repaired store: X is unchanged. Y — no log-parse
    // rows left, done, client mapping to Claude Code — is now a `locate`
    // candidate too (#819: scope no longer requires a self-report), but the
    // fixture's transcript carries no `tasqx_complete_task` call for Y, so it
    // is `skipped`, not `locate`, and nothing is written or added to the
    // totals.
    let after = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({})).unwrap()
    });
    let tasks = after["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2, "{after}");
    let x_entry = tasks
        .iter()
        .find(|t| t["task"] == x)
        .unwrap_or_else(|| panic!("task X in report: {after}"));
    assert_eq!(x_entry["action"], "unchanged");
    let y_entry = tasks
        .iter()
        .find(|t| t["task"] == y)
        .unwrap_or_else(|| panic!("task Y in report: {after}"));
    assert_eq!(y_entry["action"], "skipped", "{after}");
    assert_eq!(after["totals"], json!({ "before": 1100, "after": 1100 }));

    let _ = std::fs::remove_dir_all(&dir);
}

/// The cache buckets are volume too, and the recompute REWRITES the row it
/// keeps. Every other recompute fixture in this file spends input and output
/// only, so `cache_read_tokens` and `cache_creation_tokens` were compared
/// 0 == 0 on both sides of every before/after in the suite: a `classify_task`
/// that re-derived the two counts it could see and handed the recomputed
/// `NewTokenUsage` a hard zero for the other two passed all of them, including
/// `recompute_removes_the_double_counted_subset_window`, which reads the
/// surviving row straight out of `token_usage`. `--apply` is a one-way door
/// (undo refuses `tokens.attributed`), so cache volume dropped here is gone.
#[test]
fn recompute_carries_the_cache_buckets_into_the_rewritten_row() {
    // Line "a" spends 30/40 of cache, line "b" 70/80 — four distinct numbers,
    // so a bucket read out of the wrong slot cannot still compare equal.
    let (e, dir, x, y) = seeded_double_count_with(30, 40, 70, 80);

    // Dry == apply is already pinned by
    // `recompute_removes_the_double_counted_subset_window`, so this asserts
    // the plan straight off the one applying call.
    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2, "{r}");
    assert_eq!(tasks[0]["task"], x);
    assert_eq!(tasks[0]["action"], "recomputed", "{r}");
    assert_eq!(tasks[0]["before"], b4c(1500, 2600, 100, 120), "{r}");
    assert_eq!(
        tasks[0]["after"],
        b4c(500, 600, 70, 80),
        "X keeps the uncontested line WITH its cache volume, not a zeroed pair: {r}"
    );
    assert_eq!(tasks[1]["task"], y);
    assert_eq!(tasks[1]["action"], "recomputed", "{r}");
    assert_eq!(tasks[1]["before"], b4c(1000, 2000, 30, 40), "{r}");
    assert_eq!(tasks[1]["after"], b4c(0, 0, 0, 0), "{r}");
    // The totals are the FOUR-bucket sums, not input+output: 4320 + 3070
    // before, and line "b"'s 1250 after.
    assert_eq!(r["totals"], json!({ "before": 7390, "after": 1250 }), "{r}");

    // The report is not the store: the surviving row is read back by column.
    let x_id = task_uuid(&e, &x);
    assert_eq!(
        stored_buckets(&e, "task_id = ?1 AND source = 'log-parse'", [&x_id]),
        b4c(500, 600, 70, 80),
        "the rewritten row carries all four buckets"
    );

    // And the marker the apply appended restates the same four, so an
    // operator reading the event log sees what was banked.
    let v = event_payload_for(&e, &x_id, "tokens.attributed");
    assert_eq!(v["totals"], b4c(500, 600, 70, 80), "{v}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recompute_downgrades_when_the_transcript_is_gone() {
    let dir = scratch_dir("gone");
    let transcript = dir.join("sess-9.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"g","usage":{"input_tokens":800,"output_tokens":900}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 800, "output_tokens": 900,
    }))
    .unwrap();
    // The transcript is deleted before the recompute runs: the stored counts
    // cannot be re-derived, so they are kept — confidence-stripped, never
    // deleted blind.
    std::fs::remove_file(&transcript).unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "downgraded", "{r}");
    assert_eq!(entry["before"], b4(800, 900));
    assert_eq!(entry["after"], b4(800, 900), "counts are kept, not deleted");
    assert_eq!(r["totals"], json!({ "before": 1700, "after": 1700 }));

    let (input, confidence): (i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, confidence FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(input, 800, "counts untouched");
    assert_eq!(confidence, "low", "the high label is stripped");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A pre-upgrade bank (no recorded sample ids) whose totals, confidence and
/// tool already equal the re-derived measurement is NOT `unchanged`: the
/// recompute must rewrite it once so the ids get recorded, and only then is it
/// stable. Without the id conjunct the row reads as unchanged and nothing is
/// ever backfilled.
#[test]
fn recompute_backfills_sample_ids_onto_an_otherwise_identical_bank() {
    let dir = scratch_dir("backfill");
    let transcript = dir.join("sess-bf.jsonl");
    std::fs::write(
        &transcript,
        format!(
            "{}\n",
            claude_line("2026-07-25T09:47:00.000Z", "bf", 800, 900, 0, 0)
        ),
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let id = task_uuid(&e, &t);
    pin_created(&e, &id, "2026-07-25T09:40:00Z");
    pin_done(&e, &id, "2026-07-25T10:00:00Z", &path);
    // No `session_id` on the done, so the re-derived confidence is medium and
    // matches this row exactly; the only difference is the missing ids.
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 800, "output_tokens": 900,
    }))
    .unwrap();

    let action = |dry_run: bool| {
        let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": dry_run })).unwrap();
        r["tasks"][0]["action"].as_str().unwrap().to_string()
    };
    assert_eq!(
        action(true),
        "recomputed",
        "ids are missing, so not unchanged"
    );
    assert_eq!(action(false), "recomputed");
    let payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'tokens.attributed' ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(v["sample_ids"], json!(["bf"]), "{v}");
    assert_eq!(action(true), "unchanged", "the backfilled bank is stable");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The recompute replays tasks in the order their live ticks banked. A marker
/// from before `measurement` was recorded carries only non-zero `totals`; it
/// still counts as the bank instant. Task Q's legacy marker (rowid 2) sits
/// between P's empty marker (rowid 1) and P's own legacy bank (rowid 3), so Q
/// replays first only if the legacy shape is recognised as a bank.
#[test]
fn recompute_orders_by_a_legacy_totals_only_marker() {
    let dir = scratch_dir("legacy");
    let e = engine();
    let mut tasks = Vec::new();
    for name in ["p", "q"] {
        let transcript = dir.join(format!("{name}.jsonl"));
        std::fs::write(
            &transcript,
            format!(
                "{}\n",
                claude_line("2026-07-25T09:47:00.000Z", name, 10, 20, 0, 0)
            ),
        )
        .unwrap();
        let path = transcript.to_string_lossy().into_owned();
        let t = e.task_add(&json!({ "title": name })).unwrap()["short_id"].clone();
        e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
            .unwrap();
        e.token_attribute(&json!({
            "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
            "samples": 1, "input_tokens": 10, "output_tokens": 20,
        }))
        .unwrap();
        tasks.push(t);
    }
    let (p, q) = (tasks[0].clone(), tasks[1].clone());
    let legacy =
        json!({ "samples": 1, "totals": { "input_tokens": 10, "output_tokens": 20 } }).to_string();
    let conn = e.conn();
    // P's rowid-1 marker becomes an empty one, then P banks again, legacy
    // shaped, after Q's.
    conn.execute(
        "INSERT INTO events (id, entity, entity_id, op, payload, ts, actor) \
         SELECT 'legacy-p', entity, entity_id, op, ?1, ts, actor FROM events \
         WHERE op = 'tokens.attributed' AND entity_id = ?2",
        (&legacy, task_uuid(&e, &p)),
    )
    .unwrap();
    conn.execute(
        "UPDATE events SET payload = '{\"samples\":0}' WHERE op = 'tokens.attributed' \
         AND entity_id = ?1 AND id != 'legacy-p'",
        [task_uuid(&e, &p)],
    )
    .unwrap();
    conn.execute(
        "UPDATE events SET payload = ?1 WHERE op = 'tokens.attributed' AND entity_id = ?2",
        (&legacy, task_uuid(&e, &q)),
    )
    .unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    let order: Vec<_> = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["task"].clone())
        .collect();
    assert_eq!(order, vec![q, p], "{r}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// #220: the `downgraded` arm strips confidence in place and used to record
/// only `{"action":"downgraded","recompute":true}` — no measurement id, no
/// previous confidence, no counts. `--apply` is a one-way door (undo refuses
/// `tokens.attributed`, there is no `token.remove` for this to fall back on),
/// so an event that cannot name what it touched leaves an applied repair
/// unrecoverable even though nothing here was actually deleted.
#[test]
fn recompute_downgrade_event_records_the_measurement_id_and_previous_confidence() {
    let dir = scratch_dir("gone-audit");
    let transcript = dir.join("sess-9.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"g","usage":{"input_tokens":800,"output_tokens":900}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 800, "output_tokens": 900,
    }))
    .unwrap();
    let measurement_id: String = e
        .conn()
        .query_row(
            "SELECT id FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    // The transcript is deleted before the recompute runs, same as the test
    // above — the counts cannot be re-derived, so they are kept.
    std::fs::remove_file(&transcript).unwrap();

    dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();

    let payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'tokens.attributed' ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(v["action"], "downgraded", "{v}");
    assert_eq!(v["confidence"], "low", "the NEW confidence: {v}");
    let measurements = v["measurements"]
        .as_array()
        .unwrap_or_else(|| panic!("no `measurements` in the downgrade event: {v}"));
    assert_eq!(measurements.len(), 1, "{v}");
    assert_eq!(measurements[0]["id"], measurement_id, "{v}");
    assert_eq!(
        measurements[0]["confidence"], "high",
        "the PREVIOUS confidence, not the one it was stripped to: {v}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recompute_never_touches_self_report_or_otel_rows() {
    let dir = scratch_dir("sources");
    let transcript = dir.join("sess-2.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"c","usage":{"input_tokens":100,"output_tokens":200}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": a, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let a_id = task_uuid(&e, &a);
    pin_created(&e, &a_id, "2026-07-25T09:40:00Z");
    pin_done(&e, &a_id, "2026-07-25T10:00:00Z", &path);
    // A wrong pre-D50 bank, plus an otel measurement on the same task.
    e.token_attribute(&json!({
        "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 999, "output_tokens": 999,
    }))
    .unwrap();
    e.token_add(&json!({
        "ref": a, "tool": "claude-code", "source": "otel", "confidence": "high",
        "input_tokens": 42, "output_tokens": 7,
    }))
    .unwrap();
    // A second task measured purely by self-report: out of scope entirely.
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": b, "tool": "cursor", "input_tokens": 5, "output_tokens": 5 }))
        .unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1, "only the log-parse task is in scope: {r}");
    assert_eq!(tasks[0]["task"], a);
    // The bank no longer matches the transcript and nothing is contested:
    // only contest removes tokens (D50 as amended), so the wrong counts are
    // kept and distrusted rather than rewritten.
    assert_eq!(tasks[0]["action"], "downgraded");
    assert_eq!(tasks[0]["after"], b4(999, 999));

    // The log-parse row was kept, confidence-stripped...
    let (input, output, confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE source = 'log-parse'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((input, output), (999, 999));
    assert_eq!(confidence, "low");
    // ...while the otel and self-report rows survive untouched.
    let otel_input: i64 = e
        .conn()
        .query_row(
            "SELECT input_tokens FROM token_usage WHERE source = 'otel'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(otel_input, 42);
    let self_report_input: i64 = e
        .conn()
        .query_row(
            "SELECT input_tokens FROM token_usage WHERE source = 'self-report'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(self_report_input, 5);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Seed a self-report row directly, bypassing `token_add`'s #208 guard: the
/// two tests below deliberately construct the state that guard now refuses to
/// create through the API (a self-report on top of a task the automated
/// pipeline already banked) because it is exactly the PRE-fix history
/// `tokens.recompute`'s `channel_conflict` action exists to repair. Real
/// history from before the guard shipped is indistinguishable from this.
fn seed_self_report_row(e: &Engine, task_id: &str, tool: &str, input: i64, output: i64) {
    e.conn()
        .execute(
            "INSERT INTO token_usage (id, task_id, tool, source, model, input_tokens, \
             output_tokens, cache_read_tokens, cache_creation_tokens, confidence, created) \
             VALUES (?1, ?2, ?3, 'self-report', NULL, ?4, ?5, 0, 0, 'medium', ?6)",
            rusqlite::params![
                tasqx_core::clock::uuid_v7().to_string(),
                task_id,
                tool,
                input,
                output,
                tasqx_core::clock::now().to_string(),
            ],
        )
        .unwrap();
}

/// Decision 1: one task never mixes channels. Pre-TOCTOU-fix history can hold
/// BOTH a log-parse and a self-report row for one task; the recompute resolves
/// the conflict toward the caller's own report. The result shape choice: this
/// is the distinct `channel_conflict` action with `after: null` — the task's
/// log-parse rows are removed outright, and its real spend is the self-report,
/// which is not this verb's to restate.
#[test]
fn recompute_resolves_a_channel_conflict_toward_the_self_report() {
    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code",
                 "transcript_path": "/no/such/transcript.jsonl" }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    // The same task later self-reported through the other door (token.add) —
    // seeded directly (#208 now refuses this through the API; see
    // `seed_self_report_row`).
    seed_self_report_row(&e, &task_uuid(&e, &t), "claude-code", 111, 222);

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "channel_conflict", "{r}");
    assert_eq!(entry["before"], b4(1000, 2000));
    assert!(entry["after"].is_null(), "{r}");
    assert_eq!(r["totals"], json!({ "before": 3000, "after": 0 }));

    // The log-parse rows are gone outright — not recomputed, not downgraded —
    // and the self-report row is untouched.
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        0
    );
    let self_report_input: i64 = e
        .conn()
        .query_row(
            "SELECT input_tokens FROM token_usage WHERE source = 'self-report'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(self_report_input, 111);
}

/// #220: the `channel_conflict` arm deletes the task's log-parse rows outright
/// and used to record only `{"action":"channel_conflict","samples":0}` — no
/// measurement id, no counts. Compare the rich payload a live bank writes
/// (`recompute_replace`'s `usage` branch: source, tool, confidence, totals,
/// measurement) — an applied repair here recorded strictly less right beside
/// it, and the deleted row is unrecoverable from the store once it is gone.
#[test]
fn recompute_channel_conflict_event_records_the_removed_measurement() {
    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code",
                 "transcript_path": "/no/such/transcript.jsonl" }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    let measurement_id: String = e
        .conn()
        .query_row(
            "SELECT id FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    // The same task later self-reported through the other door (token.add) —
    // seeded directly (#208 now refuses this through the API; see
    // `seed_self_report_row`).
    seed_self_report_row(&e, &task_uuid(&e, &t), "claude-code", 111, 222);

    dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();

    let payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'tokens.attributed' ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(v["action"], "channel_conflict", "{v}");
    let measurements = v["measurements"]
        .as_array()
        .unwrap_or_else(|| panic!("no `measurements` in the removal event: {v}"));
    assert_eq!(measurements.len(), 1, "{v}");
    assert_eq!(measurements[0]["id"], measurement_id, "{v}");
    assert_eq!(measurements[0]["input_tokens"], 1000, "{v}");
    assert_eq!(measurements[0]["output_tokens"], 2000, "{v}");
}

/// The recompute's stored-row read maps `tool` and all four buckets too;
/// four distinct counts so a swapped column shows in the removal event.
#[test]
fn recompute_channel_conflict_event_records_all_four_buckets_and_the_tool() {
    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code",
                 "transcript_path": "/no/such/transcript.jsonl" }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "tool-z", "confidence": "medium",
        "samples": 1, "input_tokens": 5, "output_tokens": 9,
        "cache_read_tokens": 7, "cache_creation_tokens": 11,
    }))
    .unwrap();
    seed_self_report_row(&e, &task_uuid(&e, &t), "claude-code", 111, 222);

    dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();

    let payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'tokens.attributed' ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let m = &v["measurements"][0];
    assert_eq!(m["tool"], "tool-z", "{v}");
    assert_eq!(m["confidence"], "medium", "{v}");
    assert_eq!(m["input_tokens"], 5, "{v}");
    assert_eq!(m["output_tokens"], 9, "{v}");
    assert_eq!(m["cache_read_tokens"], 7, "{v}");
    assert_eq!(m["cache_creation_tokens"], 11, "{v}");
}

/// Task #81's shape: a reopen + re-complete banked the same window twice, so
/// one task holds two log-parse rows for one spend. The per-task
/// delete-all-then-reinsert collapses them to the one recomputed survivor.
#[test]
fn recompute_collapses_reopen_duplicates_to_one_row() {
    let dir = scratch_dir("dup");
    let transcript = dir.join("sess-3.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let t_id = task_uuid(&e, &t);
    pin_created(&e, &t_id, "2026-07-25T09:40:00Z");
    pin_done(&e, &t_id, "2026-07-25T10:00:00Z", &path);
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    // Reopen + re-complete: a fresh done past the old marker re-enters the
    // attribution queue, and the second bank duplicates the first.
    e.task_reopen(&json!({ "ref": t })).unwrap();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    pin_done(&e, &t_id, "2026-07-25T10:00:00Z", &path);
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        2,
        "the seeded duplicate must exist for this test to prove anything"
    );

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "recomputed", "{r}");
    assert_eq!(
        entry["before"],
        b4(2000, 4000),
        "both duplicate rows summed"
    );
    assert_eq!(entry["after"], b4(1000, 2000), "one survivor");
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        1
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The general shape of #81, where the two duplicate rows do NOT happen to
/// hold the identical total: the first claim covers only its own cycle's
/// sample, the second (post-reopen) claim's window widens back to the task's
/// first-ever start (`WindowScan`/`pending_attributions_located` window a task by its
/// earliest `start` and latest `done`, not per re-open cycle) and re-sums
/// BOTH samples, double-banking the first. Unlike
/// `recompute_collapses_reopen_duplicates_to_one_row`, no stored row equals
/// the recomputed total here, which is exactly the shape the old per-row
/// equality filter mishandled: with nothing CONTESTED and no row matching,
/// it fell to the keep-and-downgrade arm and left the double-count standing
/// (confidence merely downgraded to `low`) instead of collapsing it.
#[test]
fn recompute_collapses_reopen_duplicates_even_when_no_row_matches_the_total() {
    let dir = scratch_dir("dup-widened");
    let transcript = dir.join("sess-4.jsonl");
    std::fs::write(
        &transcript,
        "{\"timestamp\":\"2026-07-25T09:47:00.000Z\",\"message\":{\"id\":\"a\",\"usage\":{\"input_tokens\":1000,\"output_tokens\":2000}}}\n\
         {\"timestamp\":\"2026-07-25T09:55:00.000Z\",\"message\":{\"id\":\"b\",\"usage\":{\"input_tokens\":500,\"output_tokens\":800}}}\n",
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let t_id = task_uuid(&e, &t);
    pin_created(&e, &t_id, "2026-07-25T09:40:00Z");

    // Cycle 1: done at 09:50, its window [09:40, 09:50] sees only sample "a".
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    pin_done(&e, &t_id, "2026-07-25T09:50:00Z", &path);
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();

    // Reopen + re-complete: the window's START stays pinned at the task's
    // ORIGINAL creation (#81 — a reopen restarts measurement at the first
    // interval, not the reopen instant), so cycle 2's window is
    // [09:40, 10:00] and sees BOTH samples — re-banking "a" a second time
    // alongside the genuinely-new "b".
    e.task_reopen(&json!({ "ref": t })).unwrap();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done' \
             AND rowid = (SELECT MAX(rowid) FROM events WHERE entity_id = ?2 AND op = 'done')",
            (done_payload("2026-07-25T10:00:00Z", &path), t_id.as_str()),
        )
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 2, "input_tokens": 1500, "output_tokens": 2800,
    }))
    .unwrap();

    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        2,
        "the seeded duplicate must exist for this test to prove anything"
    );

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(
        entry["before"],
        b4(2500, 4800),
        "both rows summed: sample a counted in cycle 1 AND again in cycle 2's widened window"
    );
    assert_eq!(
        entry["action"], "recomputed",
        "the duplicate must collapse, not merely downgrade in place: {r}"
    );
    assert_eq!(
        entry["after"],
        b4(1500, 2800),
        "each sample counted exactly once across both claim events"
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        1
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// An accurate, uncontested, already-claimed measurement is left alone: no
/// row churn, no new marker, action `unchanged`.
#[test]
fn recompute_leaves_an_accurate_uncontested_measurement_alone() {
    let dir = scratch_dir("same");
    let transcript = dir.join("sess-4.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let t_id = task_uuid(&e, &t);
    pin_created(&e, &t_id, "2026-07-25T09:40:00Z");
    pin_done(&e, &t_id, "2026-07-25T10:00:00Z", &path);
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000, "sample_ids": ["a"],
    }))
    .unwrap();
    let row_id_before: String = e
        .conn()
        .query_row("SELECT id FROM token_usage", [], |row| row.get(0))
        .unwrap();
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    assert_eq!(r["tasks"][0]["action"], "unchanged", "{r}");
    assert_eq!(r["totals"], json!({ "before": 3000, "after": 3000 }));

    // No writes at all: the row was not even rewritten in place.
    let row_id_after: String = e
        .conn()
        .query_row("SELECT id FROM token_usage", [], |row| row.get(0))
        .unwrap();
    assert_eq!(row_id_after, row_id_before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);

    let _ = std::fs::remove_dir_all(&dir);
}

/// The claim set is REBUILT in marker order as the recompute walks history:
/// a task whose transcript no longer resolves keeps its banked claim
/// (downgraded, not dissolved), and that claim still contests the same sample
/// id in a LATER task's recompute even across a different transcript file and
/// no window overlap — identity is global (D50 Decision 2, as amended).
#[test]
fn recompute_rebuilt_claims_contest_by_identity_across_sources() {
    let dir = scratch_dir("claims");
    let copy = dir.join("copy.jsonl");
    std::fs::write(
        &copy,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let copy_path = copy.to_string_lossy().into_owned();
    let gone_path = dir.join("gone.jsonl").to_string_lossy().into_owned();

    let e = engine();
    let x = e.task_add(&json!({ "title": "X" })).unwrap()["short_id"].clone();
    let y = e.task_add(&json!({ "title": "Y" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": x, "client": "claude-code", "transcript_path": gone_path }))
        .unwrap();
    e.task_done(&json!({ "ref": y, "client": "claude-code", "transcript_path": copy_path }))
        .unwrap();
    let (x_id, y_id) = (task_uuid(&e, &x), task_uuid(&e, &y));
    // Disjoint windows, different files, no session ids: nothing but the
    // sample's identity connects the two banks.
    pin_created(&e, &x_id, "2026-07-25T09:00:00Z");
    pin_done(&e, &x_id, "2026-07-25T09:10:00Z", &gone_path);
    pin_created(&e, &y_id, "2026-07-25T09:40:00Z");
    pin_done(&e, &y_id, "2026-07-25T10:00:00Z", &copy_path);
    // X banked "a" first, WITH its id persisted; Y's bank of the same id is
    // the theft the recompute must refuse.
    e.token_attribute(&json!({
        "ref": x, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000, "sample_ids": ["a"],
    }))
    .unwrap();
    e.token_attribute(&json!({
        "ref": y, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks[0]["task"], x);
    assert_eq!(
        tasks[0]["action"], "downgraded",
        "X's transcript is gone; its counts and its claim survive: {r}"
    );
    assert_eq!(tasks[1]["task"], y);
    assert_eq!(tasks[1]["action"], "recomputed", "{r}");
    assert_eq!(
        tasks[1]["after"],
        b4(0, 0),
        "sample `a` is already claimed by X — banked for no one else: {r}"
    );
    assert_eq!(r["totals"], json!({ "before": 6000, "after": 3000 }));

    let _ = std::fs::remove_dir_all(&dir);
}

/// `dry_run` guards the one destructive verb in the API, so a value that is
/// not a boolean is refused — never coerced, never silently defaulted.
#[test]
fn recompute_refuses_a_non_boolean_dry_run() {
    let e = engine();
    let err = dispatch(&e, "tokens.recompute", &json!({ "dry_run": "false" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("dry_run"), "{}", err.message);
    // The params gate applies like everywhere else.
    let err = dispatch(&e, "tokens.recompute", &json!({ "apply": true })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("apply"), "{}", err.message);
}

/// Bank one task's spend through the REAL tick path (pending set → compute →
/// attribute), so the marker carries whatever the live tick would persist —
/// including `sample_ids`. The window is pinned to [10:00, 10:30] on
/// 2026-07-25 and the tick runs at 10:35.
fn bank_live(e: &Engine, sid: &serde_json::Value, transcript: &std::path::Path) {
    use tasqx_core::test_support::attribute_one;

    e.task_start(&json!({ "ref": sid })).unwrap();
    let path = transcript.to_string_lossy().into_owned();
    e.task_done(&json!({ "ref": sid, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let id = task_uuid(e, sid);
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    pin_done(e, &id, "2026-07-25T10:30:00Z", &path);

    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    let pending = pending_entries(e);
    let pa = pending
        .iter()
        .find(|p| p.task_id == id)
        .expect("the completed task is pending attribution");
    let r = compute_attribution(pa, now).unwrap();
    assert!(r.found, "the live bank must succeed");
    attribute_one(e, pa, &r).unwrap();
}

/// D50 Decision 3 as amended: ONLY CONTEST REMOVES TOKENS. An honestly banked,
/// uncontested measurement whose sample is later re-emitted with a stamp past
/// the window's end (the documented mid-write drift; dedupe keeps the last
/// stamp) re-reads as zero — with no contest, that is evidence drift, and the
/// row must be kept and downgraded exactly like an unreadable transcript,
/// never deleted.
#[test]
fn recompute_keeps_and_downgrades_an_uncontested_drift_to_zero() {
    let dir = scratch_dir("drift-zero");
    let transcript = dir.join("sess-1.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    bank_live(&e, &t, &transcript);

    // The tool re-emits "m" stamped past the window's end. Nothing else
    // changes, and no other task exists — the measurement is uncontested.
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap();
    writeln!(f).unwrap();
    writeln!(
        f,
        r#"{{"timestamp":"2026-07-25T10:45:00.000Z","message":{{"id":"m","usage":{{"input_tokens":1000,"output_tokens":2000}}}}}}"#
    )
    .unwrap();

    let dry = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    assert_eq!(dry["tasks"][0]["action"], "downgraded", "{dry}");
    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "downgraded", "{r}");
    assert_eq!(entry["before"], b4(1000, 2000));
    assert_eq!(entry["after"], b4(1000, 2000), "counts kept, not deleted");

    let (input, confidence): (i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, confidence FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the uncontested row must survive the recompute");
    assert_eq!(input, 1000);
    assert_eq!(confidence, "low");

    // Convergence: a second apply reports the already-low row as unchanged.
    let again = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    assert_eq!(again["tasks"][0]["action"], "unchanged", "{again}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The partial variant of the same policy, decided as: NEVER SILENTLY SHRINK.
/// One banked sample drifts past the window edge, the other still reads fine,
/// and nothing is contested — the recompute cannot tell drift from theft at
/// sample granularity here, so the WHOLE row is kept and downgraded rather
/// than quietly rewritten to the smaller remainder.
#[test]
fn recompute_keeps_the_whole_row_when_part_of_the_evidence_drifts_uncontested() {
    let dir = scratch_dir("drift-part");
    let transcript = dir.join("sess-1.jsonl");
    std::fs::write(
        &transcript,
        concat!(
            r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m1","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
            "\n",
            r#"{"timestamp":"2026-07-25T10:20:00.000Z","message":{"id":"m2","usage":{"input_tokens":500,"output_tokens":600}}}"#,
            "\n",
        ),
    )
    .unwrap();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    bank_live(&e, &t, &transcript);

    // Only "m1" is re-emitted past the window's end; "m2" stays put.
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap();
    writeln!(
        f,
        r#"{{"timestamp":"2026-07-25T10:45:00.000Z","message":{{"id":"m1","usage":{{"input_tokens":1000,"output_tokens":2000}}}}}}"#
    )
    .unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "downgraded", "{r}");
    assert_eq!(entry["before"], b4(1500, 2600));
    assert_eq!(
        entry["after"],
        b4(1500, 2600),
        "no silent shrink to 500/600"
    );

    let (input, output, confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE source = 'log-parse'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((input, output), (1500, 2600));
    assert_eq!(confidence, "low");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The replay must follow the order live ticks BANKED measurements — the
/// earliest marker that recorded a measurement — not the earliest marker of
/// any kind. A task's first marker can be an EMPTY one (found=false, no row)
/// from before a reopen; ordering on it replays a reopened thief before the
/// task that actually banked first, handing the thief the spend
/// (rc_order_winner).
#[test]
fn recompute_replays_banks_in_the_order_they_banked_not_first_marker_order() {
    let dir = scratch_dir("bank-order");
    let copy_a = dir.join("copyA.jsonl");
    let copy_b = dir.join("copyB.jsonl");
    let line = r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#;
    std::fs::write(&copy_a, line).unwrap();
    std::fs::write(&copy_b, line).unwrap();
    let path_a = copy_a.to_string_lossy().into_owned();
    let path_b = copy_b.to_string_lossy().into_owned();

    let e = engine();
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"].clone();

    // A: first completion, attributed EMPTY (marker M1, no measurement row).
    e.task_done(&json!({ "ref": a, "client": "claude-code", "transcript_path": path_a }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 0,
    }))
    .unwrap();

    // B: banks "m" from its own byte-copy, pre-upgrade marker (M2, no ids) —
    // the LIVE owner of the spend.
    e.task_done(&json!({ "ref": b, "client": "claude-code", "transcript_path": path_b }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": b, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();

    // A: reopen + redone, post-upgrade theft of the same id (M3, with ids).
    e.task_reopen(&json!({ "ref": a })).unwrap();
    e.task_done(&json!({ "ref": a, "client": "claude-code", "transcript_path": path_a }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000, "sample_ids": ["m"],
    }))
    .unwrap();

    // Pin windows so both cover the 10:10 stamp in their own files.
    let (a_id, b_id) = (task_uuid(&e, &a), task_uuid(&e, &b));
    pin_created(&e, &a_id, "2026-07-25T10:00:00Z");
    pin_created(&e, &b_id, "2026-07-25T10:05:00Z");
    pin_done(&e, &a_id, "2026-07-25T10:45:00Z", &path_a);
    pin_done(&e, &b_id, "2026-07-25T10:30:00Z", &path_b);

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    // B banked FIRST (its measuring marker precedes A's; A's earlier marker
    // was empty), so B is replayed first and re-earns the claim on "m"...
    assert_eq!(tasks[0]["task"], b, "{r}");
    assert_eq!(
        tasks[0]["after"],
        b4(1000, 2000),
        "the live owner keeps: {r}"
    );
    // ...and the reopened thief finds "m" contested and is zeroed.
    assert_eq!(tasks[1]["task"], a, "{r}");
    assert_eq!(tasks[1]["action"], "recomputed", "{r}");
    assert_eq!(tasks[1]["after"], b4(0, 0), "the thief is zeroed: {r}");

    let owners: Vec<(i64, i64)> = {
        let mut stmt = e
            .conn()
            .prepare(
                "SELECT t.short_id, u.input_tokens FROM token_usage u \
                 JOIN tasks t ON t.id = u.task_id WHERE u.source='log-parse'",
            )
            .unwrap();
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert_eq!(
        owners,
        vec![(b.as_i64().unwrap(), 1000)],
        "one row, owned by the live owner"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The channel_conflict arm removes a task's log-parse rows because its real
/// spend is the self-report — but the samples its bank CONSUMED stay consumed:
/// the banked ids must enter the in-pass claim set exactly like the downgrade
/// arm's, or a later task's recompute re-earns the same spend and the
/// double-count reappears across channels.
#[test]
fn channel_conflict_keeps_the_tasks_banked_claims_contesting_later_tasks() {
    let dir = scratch_dir("conflict-claims");
    let copy = dir.join("copy.jsonl");
    std::fs::write(
        &copy,
        r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let copy_path = copy.to_string_lossy().into_owned();
    let gone_path = dir.join("gone.jsonl").to_string_lossy().into_owned();

    let e = engine();
    let c = e.task_add(&json!({ "title": "C" })).unwrap()["short_id"].clone();
    let d = e.task_add(&json!({ "title": "D" })).unwrap()["short_id"].clone();
    // C banked "m" first, WITH its id persisted — then also self-reported
    // (pre-TOCTOU-fix history), which makes it a channel conflict.
    e.task_done(&json!({ "ref": c, "client": "claude-code", "transcript_path": gone_path }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": c, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000, "sample_ids": ["m"],
    }))
    .unwrap();
    // Seeded directly (#208 now refuses this through `token_add`; see
    // `seed_self_report_row`).
    seed_self_report_row(&e, &task_uuid(&e, &c), "claude-code", 111, 222);
    // D banked the same id later from its own byte-copy, in a disjoint window.
    e.task_done(&json!({ "ref": d, "client": "claude-code", "transcript_path": copy_path }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": d, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    let (c_id, d_id) = (task_uuid(&e, &c), task_uuid(&e, &d));
    pin_created(&e, &c_id, "2026-07-25T09:00:00Z");
    pin_done(&e, &c_id, "2026-07-25T09:10:00Z", &gone_path);
    pin_created(&e, &d_id, "2026-07-25T10:00:00Z");
    pin_done(&e, &d_id, "2026-07-25T10:30:00Z", &copy_path);

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks[0]["task"], c, "{r}");
    assert_eq!(tasks[0]["action"], "channel_conflict", "{r}");
    assert_eq!(tasks[1]["task"], d, "{r}");
    assert_eq!(
        tasks[1]["after"],
        b4(0, 0),
        "sample `m` stays consumed by C's bank even though C's rows moved \
         aside for its self-report — D must not re-earn it: {r}"
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        0
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Two implementations of one figure, checked against each other over all four
/// buckets: the live tick (`compute_attribution` → `token_attribute`) and
/// `tokens.recompute`'s own re-derivation of the same window. Every other
/// `bank_live` fixture here spends input and output only, so a bucket dropped
/// on EITHER side still compared 0 == 0 and the recompute still answered
/// `unchanged` — the one action that asserts the two agree.
#[test]
fn a_live_bank_and_a_recompute_agree_on_all_four_buckets() {
    let dir = scratch_dir("four-buckets");
    let transcript = dir.join("sess-5.jsonl");
    // Both lines sit inside `bank_live`'s [10:00, 10:30] window, and every one
    // of the eight counts is distinct: a bucket crossed with another shows up
    // as a wrong number rather than a coincidence.
    std::fs::write(
        &transcript,
        format!(
            "{}\n{}\n",
            claude_line("2026-07-25T10:10:00.000Z", "p", 100, 200, 300, 400),
            claude_line("2026-07-25T10:20:00.000Z", "q", 10, 20, 30, 40),
        ),
    )
    .unwrap();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    bank_live(&e, &t, &transcript);

    // What the live tick banked, through the ordinary read surface.
    let got = dispatch(&e, "task.get", &json!({ "ref": t })).unwrap();
    let tokens = got["tokens"].as_array().unwrap();
    assert_eq!(tokens.len(), 1, "one measurement for one window: {got}");
    assert_eq!(tokens[0]["source"], "log-parse", "{got}");
    assert_eq!(tokens[0]["input_tokens"], 110, "{got}");
    assert_eq!(tokens[0]["output_tokens"], 220, "{got}");
    assert_eq!(
        tokens[0]["cache_read_tokens"], 330,
        "the live tick must carry the transcript's cache reads: {got}"
    );
    assert_eq!(
        tokens[0]["cache_creation_tokens"], 440,
        "…and its cache creation: {got}"
    );

    // What the recompute makes of the same window: identical, bucket for
    // bucket, which is the whole content of `unchanged`. Dry == apply is
    // already pinned by `recompute_removes_the_double_counted_subset_window`,
    // so this asserts off the one applying call.
    let rows_before = count(&e, "SELECT COUNT(*) FROM token_usage");
    let applied = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entries = applied["tasks"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{applied}");
    assert_eq!(
        entries[0]["action"], "unchanged",
        "the two implementations must agree: {applied}"
    );
    assert_eq!(entries[0]["before"], b4c(110, 220, 330, 440), "{applied}");
    assert_eq!(entries[0]["after"], b4c(110, 220, 330, 440), "{applied}");
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM token_usage"),
        rows_before,
        "an unchanged task is no row churn"
    );
    assert_eq!(
        stored_buckets(&e, "source = 'log-parse'", []),
        b4c(110, 220, 330, 440),
        "the stored row is untouched"
    );

    let _ = std::fs::remove_dir_all(&dir);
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

// ---- tokens.recompute: D188 backfill via `locate` (#817) -------------------
//
// A self-reported task with NO log-parse row of its own is out of
// `classify_task`'s `stored`-keyed scope entirely; these tests exercise the
// separate `locate` path `token_recompute` runs for exactly that gap.

/// Serialises the tests that override `$HOME`/`$CLAUDE_CONFIG_DIR`/
/// `$USERPROFILE` to isolate `locate_transcripts_by_task_call`'s filesystem
/// scan from a developer's real `~/.claude` — the same hazard, and the same
/// fix, `attribution.rs`'s own `DISCOVERY_ENV` guards against.
static LOCATE_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Points every one of Claude Code's default root candidates at `dir` for the
/// duration of `f`, restoring every variable afterward. The caller must
/// already hold [`LOCATE_ENV`].
fn with_isolated_home<R>(dir: &std::path::Path, f: impl FnOnce() -> R) -> R {
    let prev_cfg = std::env::var_os("CLAUDE_CONFIG_DIR");
    let prev_home = std::env::var_os("HOME");
    let prev_profile = std::env::var_os("USERPROFILE");
    // SAFETY: the caller holds `LOCATE_ENV`, the only lock this binary uses
    // around these three variables.
    unsafe {
        std::env::set_var("CLAUDE_CONFIG_DIR", dir);
        std::env::set_var("HOME", dir);
        std::env::set_var("USERPROFILE", dir);
    }
    let out = f();
    unsafe {
        match prev_cfg {
            Some(v) => std::env::set_var("CLAUDE_CONFIG_DIR", v),
            None => std::env::remove_var("CLAUDE_CONFIG_DIR"),
        }
        match prev_home {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
        match prev_profile {
            Some(v) => std::env::set_var("USERPROFILE", v),
            None => std::env::remove_var("USERPROFILE"),
        }
    }
    out
}

/// A `done` payload carrying only a `client` — no `transcript_path`, no
/// `session_id` — a `locate` candidate's completion: D188's only anchor for
/// it is the task's own call, never an explicit path.
fn pin_done_client_only(e: &Engine, task_uuid: &str, completed: &str, client: &str) {
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
            (
                json!({ "completed": completed, "client": client }).to_string(),
                task_uuid,
            ),
        )
        .unwrap();
}

/// A Claude Code transcript line recording a `tasqx_complete_task` MCP call
/// naming `short_id`, timestamped `ts` — D188's location anchor.
fn complete_task_call(ts: &str, msg_id: &str, short_id: i64) -> String {
    json!({
        "type": "assistant",
        "timestamp": ts,
        "message": {
            "id": msg_id,
            "content": [{
                "type": "tool_use",
                "name": "mcp__tasqx__tasqx_complete_task",
                "input": { "ref": short_id },
            }],
        },
    })
    .to_string()
}

/// A self-reported, done task with no log-parse row and no explicit
/// `transcript_path` — a `locate` candidate — with a Claude Code session file
/// under `dir` holding its own `tasqx_complete_task` call plus one usage line,
/// both timestamped inside `[window_start, window_end]`
/// (`2026-07-24T10:00:00Z..10:10:00Z`).
fn seeded_locate_candidate(dir: &std::path::Path) -> (Engine, i64, String) {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(&json!({
        "ref": sid, "client": "claude-code", "input_tokens": 50, "output_tokens": 90,
    }))
    .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");

    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 43_000_000, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", sid),
        ),
    )
    .unwrap();

    (e, sid, uuid)
}

/// (a) D188 backfill: a dry-run lists `locate` with the transcript's own
/// buckets; `--apply` appends a fresh HIGH log-parse row beside the untouched
/// self-report, and the task's rolled-up total (`fresh_tokens`, D188's
/// best-confidence aggregation) reads the transcript, not the self-report.
#[test]
fn locate_dry_run_lists_the_transcript_and_apply_supersedes_the_self_report() {
    let dir = scratch_dir("locate-found");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (e, sid, uuid) = with_isolated_home(&dir, || seeded_locate_candidate(&dir));

    let dry = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({})).unwrap()
    });
    let entry = dry["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {dry}"));
    assert_eq!(entry["action"], "locate", "{dry}");
    assert_eq!(entry["before"], b4c(0, 0, 0, 0), "{dry}");
    assert_eq!(entry["after"], b4c(400, 105_000, 43_000_000, 0), "{dry}");
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source = 'log-parse'"
        ),
        0,
        "dry-run writes nothing"
    );

    let applied = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    assert_eq!(applied["tasks"], dry["tasks"], "apply performs the plan");

    let rows: Vec<(String, String, i64, i64)> = {
        let mut stmt = e
            .conn()
            .prepare(
                "SELECT source, confidence, input_tokens, output_tokens FROM token_usage \
                 WHERE task_id = ?1 ORDER BY id",
            )
            .unwrap();
        stmt.query_map([&uuid], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    assert_eq!(
        rows,
        vec![
            ("self-report".to_string(), "medium".to_string(), 50, 90),
            ("log-parse".to_string(), "high".to_string(), 400, 105_000),
        ],
        "the self-report stays for audit, superseded by a fresh HIGH row"
    );

    // D188's aggregation: the roll-up counts only the best tier present.
    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(
        got["fresh_tokens"], 105_400,
        "the transcript's own numbers, not summed with the self-report: {got}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (b) A second `--apply` over an already-located task is a no-op: the row it
/// wrote last time has no explicit `transcript_path` to re-verify against, so
/// `classify_task`'s generic "missing evidence" fallback must not treat it as
/// drift and downgrade it, nor treat it as a fresh conflict with its own
/// self-report (D188 parity, #817).
#[test]
fn locate_second_apply_is_a_no_op() {
    let dir = scratch_dir("locate-idempotent");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (e, sid, uuid) = with_isolated_home(&dir, || seeded_locate_candidate(&dir));
    with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let rows_after_first = count(
        &e,
        &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'"),
    );

    let second = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = second["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in second report: {second}"));
    assert_eq!(entry["action"], "unchanged", "{second}");
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        rows_after_first,
        "no row added, and the located HIGH row is not deleted"
    );
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}' AND source='log-parse' \
                 AND confidence='high'"
            )
        ),
        1,
        "the located row survives untouched"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (c) Nothing located: `skipped`, with a reason, and nothing written.
#[test]
fn locate_skips_a_self_reported_task_with_no_located_transcript() {
    let dir = scratch_dir("locate-nothing");
    std::fs::create_dir_all(&dir).unwrap(); // isolated root, deliberately empty
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(&json!({
        "ref": sid, "client": "claude-code", "input_tokens": 5, "output_tokens": 9,
    }))
    .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {r}"));
    assert_eq!(entry["action"], "skipped", "{r}");
    assert!(entry["after"].is_null(), "{r}");
    assert!(
        entry["reason"].as_str().is_some_and(|s| !s.is_empty()),
        "{r}"
    );
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        1,
        "only the original self-report row — nothing written"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (d) A sample another task already consumed is refused, exactly like the
/// D50 refusal `classify_task`'s own recompute arm honours — even though this
/// task never banked anything before.
#[test]
fn locate_refuses_a_sample_already_consumed_by_another_task() {
    let dir = scratch_dir("locate-consumed");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();

    // A: already holds a HIGH log-parse row that banked sample "m1" — seeded
    // directly, no real transcript needed for A's own half of this fixture.
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(&json!({ "ref": a })).unwrap();
    e.token_attribute(&json!({
        "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 10, "output_tokens": 20, "sample_ids": ["m1"],
    }))
    .unwrap();

    // B: a `locate` candidate whose only in-window sample is the SAME id.
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(&json!({
        "ref": b, "client": "claude-code", "input_tokens": 1, "output_tokens": 1,
    }))
    .unwrap();
    let b_uuid = task_uuid(&e, &json!(b));
    pin_created(&e, &b_uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &b_uuid, "2026-07-24T10:10:00Z", "claude-code");

    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", b),
        ),
    )
    .unwrap();

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == b)
        .unwrap_or_else(|| panic!("task #{b} in report: {r}"));
    assert_eq!(entry["action"], "skipped", "{r}");
    assert!(entry["after"].is_null(), "{r}");
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{b_uuid}' AND source='log-parse'"
            )
        ),
        0,
        "the consumed sample must not be re-banked onto B"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Review finding on #817: the D188 parity guard originally required
/// `self_reported.contains(task_id)`, but the LIVE daemon's own location path
/// (`compute_attribution` via `attribute_one`) writes the identical shape —
/// HIGH, no explicit `transcript_path` — for a task that never self-reported
/// at all, which is the ordinary case once agents stop self-reporting. This
/// drives that real path (not a hand-inserted row): `pending_attributions_located` +
/// `compute_attribution` + `attribute_one`, exactly like a daemon tick, over
/// a task with no self-report and no explicit `transcript_path` — then
/// asserts `tokens.recompute --apply` leaves the HIGH row exactly alone.
#[test]
fn locate_via_the_live_attribution_tick_survives_recompute_apply_with_no_self_report() {
    use tasqx_core::test_support::attribute_one;

    let dir = scratch_dir("locate-live-tick");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // No `input_tokens`/`output_tokens` at all — no self-report, the shape
    // most tasks will carry once agents stop self-reporting.
    e.task_done(&json!({ "ref": sid, "client": "claude-code" }))
        .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");

    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", sid),
        ),
    )
    .unwrap();

    let now: jiff::Timestamp = "2026-07-24T10:15:00Z".parse().unwrap();
    with_isolated_home(&dir, || {
        let pending = pending_entries(&e);
        let pa = pending
            .iter()
            .find(|p| p.short_id == sid)
            .expect("the task is pending attribution");
        let result = compute_attribution(pa, now).expect("compute_attribution");
        assert!(result.found, "the located transcript must be banked");
        assert_eq!(result.source, "log-parse");
        assert_eq!(result.confidence, "high");
        attribute_one(&e, pa, &result).expect("attribute_one");
    });

    // The live tick wrote a HIGH log-parse row — no self-report anywhere.
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}' AND source='self-report'"
            )
        ),
        0,
        "this task never self-reported"
    );
    let (before_input, before_output, before_confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&uuid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((before_input, before_output), (400, 105_000));
    assert_eq!(before_confidence, "high");

    // `tokens.recompute --apply` must leave it exactly alone.
    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {r}"));
    assert_eq!(entry["action"], "unchanged", "{r}");
    assert_eq!(entry["before"], entry["after"], "{r}");

    let (after_input, after_output, after_confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&uuid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (after_input, after_output, after_confidence.as_str()),
        (400, 105_000, "high"),
        "recompute must not downgrade a live-tick-located row"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Review finding on #817 (#816 review, located neighbours — see
/// `attribution::LocatedNeighbour`): two self-reported tasks located to the
/// SAME session file, with overlapping
/// windows, share no `transcript_path`/`session_id` in their done payloads —
/// so without the located-neighbour contest, both would bank the overlap.
/// `locate_backfill` must refuse it exactly like the live tick does, for
/// neither task.
#[test]
fn locate_backfill_refuses_an_overlap_two_tasks_share_via_one_located_file() {
    let dir = scratch_dir("locate-overlap");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();

    // A: window 10:00..10:10.
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(
        &json!({ "ref": a, "client": "claude-code", "input_tokens": 1, "output_tokens": 1 }),
    )
    .unwrap();
    let a_uuid = task_uuid(&e, &json!(a));
    pin_created(&e, &a_uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &a_uuid, "2026-07-24T10:10:00Z", "claude-code");

    // B: window 10:05..10:15 — overlaps A's by [10:05, 10:10].
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(
        &json!({ "ref": b, "client": "claude-code", "input_tokens": 1, "output_tokens": 1 }),
    )
    .unwrap();
    let b_uuid = task_uuid(&e, &json!(b));
    pin_created(&e, &b_uuid, "2026-07-24T10:05:00Z");
    pin_done_client_only(&e, &b_uuid, "2026-07-24T10:15:00Z", "claude-code");

    // One session file: A's own call, B's own call, and three usage lines —
    // one inside A only, one inside the overlap, one inside B only.
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n{}\n{}\n{}\n",
            claude_line("2026-07-24T10:02:00Z", "m-line1", 111, 222, 0, 0),
            claude_line("2026-07-24T10:08:00Z", "m-line2", 333, 444, 0, 0),
            claude_line("2026-07-24T10:13:00Z", "m-line3", 555, 666, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m-callA", a),
            complete_task_call("2026-07-24T10:14:30Z", "m-callB", b),
        ),
    )
    .unwrap();

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });

    let tasks = r["tasks"].as_array().unwrap();
    let entry_a = tasks
        .iter()
        .find(|t| t["task"] == a)
        .unwrap_or_else(|| panic!("task #{a} in report: {r}"));
    assert_eq!(entry_a["action"], "locate", "{r}");
    assert_eq!(
        entry_a["after"],
        b4c(111, 222, 0, 0),
        "A keeps only its own non-overlapping sample, not the contested overlap: {r}"
    );

    let entry_b = tasks
        .iter()
        .find(|t| t["task"] == b)
        .unwrap_or_else(|| panic!("task #{b} in report: {r}"));
    assert_eq!(entry_b["action"], "locate", "{r}");
    assert_eq!(
        entry_b["after"],
        b4c(555, 666, 0, 0),
        "B keeps only its own non-overlapping sample, not the contested overlap: {r}"
    );

    // The overlap line ("m-line2", 333/444) is banked for NEITHER task.
    let (a_input, a_output): (i64, i64) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&a_uuid],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((a_input, a_output), (111, 222));
    let (b_input, b_output): (i64, i64) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&b_uuid],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((b_input, b_output), (555, 666));

    let _ = std::fs::remove_dir_all(&dir);
}

/// (a, #819) The `locate` candidate set widens past `self_reported`: a done
/// task with NO self-report at all, whose completion tick found no
/// transcript anywhere and terminated it with an EMPTY `tokens.attributed`
/// marker (`found: false` — a pre-D188 binary's shape, or a tick that simply
/// found nothing yet). The live daemon never revisits an attributed task, so
/// a transcript holding this task's own `tasqx_complete_task` call that
/// arrives only AFTER that marker is permanently invisible to it — before
/// #819, `tokens.recompute`'s `locate` scope was keyed on `self_reported` too
/// and never saw this task either. Dry-run must list `locate`; `--apply` must
/// append the HIGH row.
#[test]
fn locate_reaches_a_done_task_with_no_self_report_and_an_empty_terminal_marker() {
    use tasqx_core::test_support::attribute_one;

    let dir = scratch_dir("locate-no-self-report-terminal");
    std::fs::create_dir_all(&dir).unwrap(); // isolated root, deliberately empty at first
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // No `input_tokens`/`output_tokens` at all — no self-report.
    e.task_done(&json!({ "ref": sid, "client": "claude-code" }))
        .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");

    // First tick: no transcript exists anywhere, so discovery finds nothing
    // and the tick terminates with an EMPTY marker — no self-report, no
    // log-parse row, nothing measured at all.
    let now: jiff::Timestamp = "2026-07-24T10:15:00Z".parse().unwrap();
    with_isolated_home(&dir, || {
        let pending = pending_entries(&e);
        let pa = pending
            .iter()
            .find(|p| p.short_id == sid)
            .expect("the task is pending attribution");
        let result = compute_attribution(pa, now).expect("compute_attribution");
        assert!(
            !result.found,
            "no transcript exists yet — this tick must terminate empty"
        );
        attribute_one(&e, pa, &result).expect("attribute_one");
    });
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        0,
        "the empty tick wrote only a marker, never a measurement"
    );

    // The transcript arrives AFTER the marker — too late for the live
    // daemon, which never revisits an attributed task.
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", sid),
        ),
    )
    .unwrap();

    let dry = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({})).unwrap()
    });
    let entry = dry["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {dry}"));
    assert_eq!(entry["action"], "locate", "{dry}");
    assert_eq!(entry["before"], b4c(0, 0, 0, 0), "{dry}");
    assert_eq!(entry["after"], b4c(400, 105_000, 0, 0), "{dry}");
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source = 'log-parse'"
        ),
        0,
        "dry-run writes nothing"
    );

    let applied = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    assert_eq!(applied["tasks"], dry["tasks"], "apply performs the plan");

    let (source, confidence, input, output): (String, String, i64, i64) = e
        .conn()
        .query_row(
            "SELECT source, confidence, input_tokens, output_tokens FROM token_usage \
             WHERE task_id = ?1",
            [&uuid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (source.as_str(), confidence.as_str(), input, output),
        ("log-parse", "high", 400, 105_000),
        "the located transcript is the only measurement this task ever gets"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (b, #819) A task that already holds a log-parse row is never a `locate`
/// candidate, self-report or not: `classify_task`'s `stored`-keyed loop
/// already owns it, and folding it into `locate_candidates` too would ask
/// `locate_backfill` to run a second, parallel decision over a task
/// `classify_task` already covers.
#[test]
fn locate_skips_a_done_task_that_already_has_a_log_parse_row() {
    let dir = scratch_dir("locate-already-has-log-parse");
    std::fs::create_dir_all(&dir).unwrap(); // isolated root, deliberately empty
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // No self-report — this is exactly the #819 shape the candidate set now
    // reaches — but a log-parse row ALREADY exists.
    e.task_done(&json!({ "ref": sid, "client": "claude-code" }))
        .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");
    e.token_attribute(&json!({
        "ref": sid, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 10, "output_tokens": 20, "sample_ids": ["m1"],
    }))
    .unwrap();

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {r}"));
    assert_ne!(
        entry["action"], "locate",
        "a task with a stored log-parse row is classify_task's, never locate's: {r}"
    );
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        1,
        "unchanged: still exactly the one row it started with"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (c, #819 review — CodeRabbit finding on PR #152) A task already measured
/// through OTLP is never a `locate` candidate, self-report or not:
/// `rollup_measurements` only ever supersedes a self-report, never an `otel`
/// row, so appending a fresh log-parse HIGH row beside a stored `otel` row
/// would double every roll-up forever (`--apply` is append-only). No self-
/// report here either — this is exactly the shape #819 widened the candidate
/// set to reach — but the stored `otel` row alone must still keep the task
/// out of scope, even with a transcript sitting right there holding its own
/// `tasqx_complete_task` call.
#[test]
fn locate_skips_a_done_task_that_already_has_an_otel_row() {
    let dir = scratch_dir("locate-already-has-otel");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // No self-report — but an OTLP measurement already covers this spend.
    e.task_done(&json!({ "ref": sid, "client": "claude-code" }))
        .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");
    e.token_attribute(&json!({
        "ref": sid, "source": "otel", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 10, "output_tokens": 20, "sample_ids": ["otel-1"],
    }))
    .unwrap();

    // A transcript holding this task's own call sits right there — if the
    // candidate filter ever regresses to "no LOG-PARSE row" alone, this is
    // located and banked beside the otel row.
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", sid),
        ),
    )
    .unwrap();

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    assert!(
        r["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["task"] != sid),
        "a task already measured through OTLP is never in scope for `locate`: {r}"
    );
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        1,
        "nothing written beside the original otel row"
    );
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}' AND source='log-parse'"
            )
        ),
        0,
        "no log-parse row must ever join the otel measurement"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
