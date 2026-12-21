//! What a lifecycle request is read as and answered with, and what a bad ref is told.

use super::*;

/// tasqx audit 2026-09 #155: the `bad_request` a bad ref gets back named
/// what the ref WAS, never what a ref is ALLOWED to be — "ref is neither
/// short_id nor UUID: @active" gives no reader still holding DESIGN.md §5
/// (which advertises ranges, comma lists and `@active`/`@last`) anywhere to
/// go, because the message that should say "and here is what actually
/// works" instead just restates the input back at them.
#[test]
fn ref_error_names_what_a_ref_may_actually_be() {
    let e = Engine::open_in_memory().unwrap();
    let err = e
        .resolve_ref_value(&json!("@active"))
        .expect_err("@active is not a resolvable ref");
    assert!(
        err.message.contains("short_id"),
        "must still name short_id: {}",
        err.message
    );
    assert!(
        err.message.contains("UUID"),
        "must still name UUID: {}",
        err.message
    );
    assert!(
        err.message.to_lowercase().contains("expected"),
        "must say what a ref may actually be, not only what this one \
         was not: {}",
        err.message
    );
}

#[test]
fn lifecycle_commands_parse_once_and_preserve_wire_results() {
    let start = commands::parse_start_task(&json!({ "ref": "42", "keep": true })).unwrap();
    assert_eq!(start.target, json!("42"));
    assert!(start.keep);

    let started: Value = commands::TaskStarted {
        id: "task-id".to_string(),
        interval_started: Some("2026-07-20T12:00:00Z".to_string()),
        short_id: 42,
        title: "the title".to_string(),
        already_running: false,
        auto_stopped: Vec::new(),
    }
    .into();
    assert_eq!(
        started,
        json!({
            "id": "task-id",
            "status": "active",
            "interval_started": "2026-07-20T12:00:00Z",
            "short_id": 42,
            "title": "the title",
            "already_running": false,
            "auto_stopped": [],
        })
    );

    let cancelled: Value = commands::TaskCancelled {
        short_id: 7,
        unblocked: vec![8, 9],
    }
    .into();
    assert_eq!(
        cancelled,
        json!({ "short_id": 7, "status": "cancelled", "unblocked": [8, 9] })
    );
}
