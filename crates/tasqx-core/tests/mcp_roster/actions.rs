//! How an action is refused: an unknown one, one outside the scope, and a check or
//! an annotation named by something that can shift.

use crate::common::{engine, is_error, mcp_call as call, ok};
use crate::listing::hint;
use crate::parity::newest_id;
use crate::{common, listed, text_of};
use serde_json::{json, Value};
use tasqx_core::{McpServer, Scope};

#[test]
fn an_action_is_checked_against_the_scope_before_anything_runs() {
    let e = engine();
    let id = common::add(&e, "read me");
    let server = McpServer::new(&e, Scope::Read);
    let got = call(
        &server,
        1,
        "tasqx_note",
        json!({ "action": "add", "body": "nope" }),
    );
    assert!(is_error(&got));
    assert!(
        text_of(&got).contains("requires write scope"),
        "{}",
        text_of(&got)
    );
    assert_eq!(common::count(&e, "SELECT COUNT(*) FROM notes"), 0);
    let got = call(
        &server,
        2,
        "tasqx_browse",
        json!({ "action": "list_projects" }),
    );
    assert!(!is_error(&got), "{got}");
    let got = call(
        &server,
        3,
        "tasqx_get_task",
        json!({ "ref": id, "brief": true }),
    );
    assert!(!is_error(&got), "{got}");
}

#[test]
fn an_unknown_or_missing_action_is_refused_naming_the_actions() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write);
    let got = call(&server, 1, "tasqx_note", json!({ "action": "frobnicate" }));
    assert!(is_error(&got));
    let t = text_of(&got);
    assert!(
        t.contains("add") && t.contains("promote") && t.contains("frobnicate"),
        "{t}"
    );
    let got = call(&server, 2, "tasqx_note", json!({ "body": "x" }));
    assert!(is_error(&got));
    assert!(text_of(&got).contains("`action`"), "{}", text_of(&got));
    let got = call(
        &server,
        3,
        "tasqx_remove",
        json!({ "object": "everything", "id": "x" }),
    );
    assert!(is_error(&got));
    assert!(text_of(&got).contains("memory"), "{}", text_of(&got));
}

/// A retried removal must not remove a second row. A position shifts once a
/// row is gone, so `tasqx_remove` takes only a stable id for a check or an
/// annotation, and nothing that takes a position claims to be idempotent.
#[test]
fn a_retried_removal_never_removes_a_second_row() {
    let e = engine();
    let id = common::add_with(&e, "three checks", json!({ "checks": ["a", "b", "c"] }));
    for body in ["first note", "second note"] {
        ok(&e, "annotation.add", json!({ "ref": id, "body": body }));
    }
    let server = McpServer::new(&e, Scope::Write);
    let checks = || common::count(&e, "SELECT COUNT(*) FROM checks");
    let notes = || common::count(&e, "SELECT COUNT(*) FROM annotations WHERE removed IS NULL");

    // A position is refused outright, number or digit string, and removes nothing.
    for (n, bad) in [json!("1"), json!(1)].into_iter().enumerate() {
        let got = call(
            &server,
            n as i64 + 1,
            "tasqx_remove",
            json!({ "object": "check", "ref": id, "id": bad }),
        );
        assert!(is_error(&got), "{got}");
        assert!(text_of(&got).contains("stable id"), "{}", text_of(&got));
        let got = call(
            &server,
            n as i64 + 10,
            "tasqx_remove",
            json!({ "object": "annotation", "ref": id, "id": bad }),
        );
        assert!(is_error(&got), "{got}");
    }
    assert_eq!((checks(), notes()), (3, 2));

    // The earlier keys are refused here too, a replay through them
    // included: `annotation_id: 1` is a position, and a second run of it
    // would scrub the note that moved up into first place.
    for n in 0..2 {
        for (object, key) in [
            ("annotation", "annotation_id"),
            ("check", "check_id"),
            ("check", "position"),
        ] {
            let got = call(
                &server,
                40 + n,
                "tasqx_remove",
                json!({ "object": object, "ref": id, key: 1 }),
            );
            assert!(is_error(&got), "{object}/{key}: {got}");
        }
        assert_eq!(
            (checks(), notes()),
            (3, 2),
            "replay {n} through an earlier key"
        );
    }

    // The same stable-id call twice removes one row; the replay changes nothing.
    let first = newest_id(&e, "SELECT id FROM checks ORDER BY position LIMIT 1");
    for n in 0..2 {
        call(
            &server,
            20 + n,
            "tasqx_remove",
            json!({ "object": "check", "ref": id, "id": first }),
        );
        assert_eq!(checks(), 2, "replay {n} removed another check");
    }
    let note = newest_id(&e, "SELECT id FROM annotations ORDER BY id LIMIT 1");
    for n in 0..2 {
        call(
            &server,
            30 + n,
            "tasqx_remove",
            json!({ "object": "annotation", "ref": id, "id": note }),
        );
        assert_eq!(notes(), 1, "replay {n} removed another note");
    }

    // The hints say the same, in both listings.
    let roster = listed(&McpServer::new(&e, Scope::Write));
    assert_eq!(
        hint(&roster, "tasqx_remove", "idempotentHint"),
        json!(false)
    );
    let legacy = listed(&McpServer::new(&e, Scope::Write).with_legacy_tools(true));
    for name in ["tasqx_remove_check", "tasqx_remove_annotation"] {
        assert_eq!(
            hint(&legacy, name, "idempotentHint"),
            json!(false),
            "{name}"
        );
    }
}

/// A check the roster cannot find is named back by the key the roster takes:
/// `id` on `tasqx_remove`, `check` on `set_check`, never the earlier keys
/// those actions refuse.
#[test]
fn a_missing_check_remedy_names_the_roster_s_own_key() {
    let e = engine();
    let id = common::add_with(&e, "one check", json!({ "checks": ["a"] }));
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_remove",
        json!({ "object": "check", "ref": id, "id": "01a00000-0000-7000-8000-000000000000" }),
    );
    let text = text_of(&got);
    assert!(is_error(&got), "{text}");
    assert!(text.contains("by its `id`"), "{text}");
    assert!(!text.contains("`position`"), "{text}");
    let got = call(
        &server,
        2,
        "tasqx_modify_task",
        json!({ "action": "set_check", "ref": id, "check": "9", "state": "passed" }),
    );
    let text = text_of(&got);
    assert!(is_error(&got), "{text}");
    assert!(text.contains("by `check`"), "{text}");
    assert!(!text.contains("`check_id`"), "{text}");
}

/// A replayed `move` by position would move the note that slid into that
/// place; `update` and `move` take a note's stable id only, like `remove`.
#[test]
fn annotate_update_and_move_take_a_stable_id_only() {
    let e = engine();
    let from = common::add(&e, "source");
    let to = common::add(&e, "target");
    for body in ["first note", "second note"] {
        ok(&e, "annotation.add", json!({ "ref": from, "body": body }));
    }
    let server = McpServer::new(&e, Scope::Write);
    let on_source = || {
        common::count(
            &e,
            "SELECT COUNT(*) FROM annotations a JOIN tasks t ON t.id = a.task_id \
             WHERE t.short_id = 1 AND a.removed IS NULL",
        )
    };
    for (n, bad) in [json!(1), json!("1")].into_iter().enumerate() {
        let got = call(
            &server,
            n as i64 + 1,
            "tasqx_annotate_task",
            json!({ "action": "move", "ref": from, "annotation_id": bad, "to": to }),
        );
        assert!(is_error(&got), "{got}");
        assert!(text_of(&got).contains("stable id"), "{}", text_of(&got));
        let got = call(
            &server,
            n as i64 + 10,
            "tasqx_annotate_task",
            json!({ "action": "update", "ref": from, "annotation_id": bad, "body": "x" }),
        );
        assert!(is_error(&got), "{got}");
    }
    assert_eq!(on_source(), 2);
    let note = newest_id(&e, "SELECT id FROM annotations ORDER BY id LIMIT 1");
    for n in 0..2 {
        call(
            &server,
            20 + n,
            "tasqx_annotate_task",
            json!({ "action": "move", "ref": from, "annotation_id": note, "to": to }),
        );
        assert_eq!(on_source(), 1, "replay {n} moved another note");
    }
}

/// Every refusal of a check reference names the key the roster takes: `check`
/// on `set_check`, `id` on `tasqx_remove`.
#[test]
fn a_refused_check_reference_names_the_roster_s_own_key() {
    let e = engine();
    let id = common::add_with(&e, "one check", json!({ "checks": ["a"] }));
    let server = McpServer::new(&e, Scope::Write);
    let refused = |tool: &str, args: Value, key: &str| {
        let got = call(&server, 1, tool, args);
        assert!(is_error(&got), "{got}");
        let message = &got["result"]["structuredContent"]["error"]["message"];
        for text in [text_of(&got).as_str(), message.as_str().unwrap()] {
            assert!(text.contains(key), "{text}");
            for earlier in ["`check_id`", "`position`", "task.get"] {
                assert!(!text.contains(earlier), "{text}");
            }
        }
    };
    for check in [
        json!(null),
        json!(false),
        json!(""),
        json!("0"),
        json!(1.5),
        json!({}),
    ] {
        refused(
            "tasqx_modify_task",
            json!({ "action": "set_check", "ref": id, "state": "passed", "check": check }),
            "`check`",
        );
    }
    refused(
        "tasqx_remove",
        json!({ "object": "check", "ref": id, "id": null }),
        "`id`",
    );
}
