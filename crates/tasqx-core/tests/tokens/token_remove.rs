//! `token.remove` (#210): it deletes the one row it names, and an unknown id writes
//! nothing.

use crate::common::{count, engine};
use crate::support::event_payload;
use serde_json::json;
use tasqx_core::ErrorCode;

/// #210's only coverage before this was the response-shape case in
/// `conformance/`, which freezes the JSON's SHAPE and nothing about its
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
