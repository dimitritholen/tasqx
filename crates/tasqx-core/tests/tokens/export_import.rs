//! Measurements through a store export and import (D12).

use crate::common::{count, engine};
use serde_json::json;
use tasqx_core::ErrorCode;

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
