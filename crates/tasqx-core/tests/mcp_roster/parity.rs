//! The parity walk: every action beside the earlier tool it replaces, on twin
//! stores, leaves the same events and answers the same bytes.

use crate::common::{engine, is_error, mcp_call as call, ok, pin_clock};
use crate::{common, text_of, PIN};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// Replace every UUID-shaped run in `s` with `<id>`, so two stores that wrote
/// the same things under different ids compare equal.
pub(super) fn normalize(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let is_hex = |c: u8| c.is_ascii_hexdigit();
    while i < b.len() {
        if i + 36 <= b.len()
            && b[i..i + 36].iter().enumerate().all(|(k, c)| match k {
                8 | 13 | 18 | 23 => *c == b'-',
                _ => is_hex(*c),
            })
        {
            out.push_str("<id>");
            i += 36;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

pub(super) fn events(e: &Engine) -> Vec<(String, String, String)> {
    e.conn()
        .prepare("SELECT entity, op, COALESCE(payload, '') FROM events ORDER BY rowid")
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, normalize(&r.get::<_, String>(2)?)))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

pub(super) fn seed(e: &Engine) {
    ok(e, "project.create", json!({ "name": "p" }));
    for i in 1..=4 {
        common::add_with(
            e,
            &format!("task {i}"),
            json!({ "project": "p", "checks": ["c1", "c2"] }),
        );
    }
    ok(
        e,
        "task.add",
        json!({ "title": "proposal", "status": "triage" }),
    );
    ok(
        e,
        "task.add",
        json!({ "title": "proposal two", "status": "triage" }),
    );
    ok(
        e,
        "task.add",
        json!({ "title": "proposal three", "status": "triage" }),
    );
    ok(
        e,
        "annotation.add",
        json!({ "ref": 1, "body": "first note" }),
    );
    ok(
        e,
        "memory.add",
        json!({ "title": "ruling", "body": "the ruling body" }),
    );
    ok(e, "note.add", json!({ "body": "a quick note" }));
    ok(
        e,
        "note.add",
        json!({ "body": "another quick note\nwith more" }),
    );
}

pub(super) fn newest_id(e: &Engine, sql: &str) -> String {
    e.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// One step: the earlier tool on store A, the new tool and action on store B.
/// `args` is called with each side's engine, so ids that differ per store are
/// read from that store.
struct Step {
    legacy: &'static str,
    new: &'static str,
    legacy_args: fn(&Engine) -> Value,
    new_args: fn(&Engine) -> Value,
}

pub(super) fn ann(e: &Engine) -> String {
    newest_id(
        e,
        "SELECT id FROM annotations WHERE removed IS NULL ORDER BY id DESC LIMIT 1",
    )
}

pub(super) fn last_check(e: &Engine) -> String {
    newest_id(
        e,
        "SELECT c.id FROM checks c JOIN tasks t ON t.id = c.task_id \
         WHERE t.short_id = 1 ORDER BY c.position DESC LIMIT 1",
    )
}

pub(super) fn doc(e: &Engine) -> String {
    newest_id(e, "SELECT id FROM docs ORDER BY id DESC LIMIT 1")
}

pub(super) fn note(e: &Engine) -> String {
    newest_id(
        e,
        "SELECT id FROM notes WHERE promoted_to IS NULL ORDER BY id DESC LIMIT 1",
    )
}

#[test]
fn every_action_leaves_the_same_events_and_answer_as_the_tool_it_replaces() {
    pin_clock(PIN);
    let (a, b) = (engine(), engine());
    seed(&a);
    seed(&b);
    let (sa, sb) = (
        McpServer::new(&a, Scope::Write),
        McpServer::new(&b, Scope::Write),
    );
    let steps: Vec<Step> = vec![
        // reads
        Step {
            legacy: "tasqx_brief_task",
            new: "tasqx_get_task",
            legacy_args: |_| json!({ "ref": 1 }),
            new_args: |_| json!({ "ref": 1, "brief": true }),
        },
        Step {
            legacy: "tasqx_summary",
            new: "tasqx_report",
            legacy_args: |_| json!({ "group_by": "status" }),
            new_args: |_| json!({ "action": "summary", "group_by": "status" }),
        },
        Step {
            legacy: "tasqx_outcomes",
            new: "tasqx_report",
            legacy_args: |_| json!({}),
            new_args: |_| json!({ "action": "outcomes" }),
        },
        Step {
            legacy: "tasqx_list_projects",
            new: "tasqx_browse",
            legacy_args: |_| json!({}),
            new_args: |_| json!({ "action": "list_projects" }),
        },
        Step {
            legacy: "tasqx_list_memory",
            new: "tasqx_browse",
            legacy_args: |_| json!({}),
            new_args: |_| json!({ "action": "list_memory" }),
        },
        Step {
            legacy: "tasqx_get_memory",
            new: "tasqx_browse",
            legacy_args: |e| json!({ "id": doc(e) }),
            new_args: |e| json!({ "action": "get_memory", "id": doc(e) }),
        },
        Step {
            legacy: "tasqx_list_notes",
            new: "tasqx_browse",
            legacy_args: |_| json!({}),
            new_args: |_| json!({ "action": "list_notes" }),
        },
        Step {
            legacy: "tasqx_get_note",
            new: "tasqx_browse",
            legacy_args: |e| json!({ "id": note(e) }),
            new_args: |e| json!({ "action": "get_note", "id": note(e) }),
        },
        // task writes
        Step {
            legacy: "tasqx_modify_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 1, "set": { "priority": "H" } }),
            new_args: |_| json!({ "action": "set", "ref": 1, "set": { "priority": "H" } }),
        },
        Step {
            legacy: "tasqx_tag_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 1, "tags": ["a", "b"] }),
            new_args: |_| json!({ "action": "tag", "ref": 1, "tags": ["a", "b"] }),
        },
        Step {
            legacy: "tasqx_untag_task",
            new: "tasqx_remove",
            legacy_args: |_| json!({ "ref": 1, "tags": ["b"] }),
            new_args: |_| json!({ "object": "tag", "ref": 1, "tags": ["b"] }),
        },
        Step {
            legacy: "tasqx_add_check",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 1, "body": "c3" }),
            new_args: |_| json!({ "action": "add_check", "ref": 1, "body": "c3" }),
        },
        Step {
            legacy: "tasqx_set_check",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 1, "position": 1, "state": "passed", "evidence": "t" }),
            new_args: |_| json!({ "action": "set_check", "ref": 1, "check": "1", "state": "passed", "evidence": "t" }),
        },
        Step {
            legacy: "tasqx_remove_check",
            new: "tasqx_remove",
            legacy_args: |e| json!({ "ref": 1, "check_id": last_check(e) }),
            new_args: |e| json!({ "object": "check", "ref": 1, "id": last_check(e) }),
        },
        Step {
            legacy: "tasqx_add_dependency",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 2, "depends_on": 3 }),
            new_args: |_| json!({ "action": "depend", "ref": 2, "depends_on": "3" }),
        },
        Step {
            legacy: "tasqx_remove_dependency",
            new: "tasqx_remove",
            legacy_args: |_| json!({ "ref": 2, "depends_on": 3 }),
            new_args: |_| json!({ "object": "dependency", "ref": 2, "id": "3" }),
        },
        Step {
            legacy: "tasqx_triage_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 5, "action": "accept" }),
            new_args: |_| json!({ "action": "accept", "ref": 5 }),
        },
        Step {
            legacy: "tasqx_triage_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 6, "action": "decline", "reason": "no" }),
            new_args: |_| json!({ "action": "decline", "ref": 6, "reason": "no" }),
        },
        Step {
            legacy: "tasqx_triage_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 7, "action": "duplicate", "of": 1 }),
            new_args: |_| json!({ "action": "duplicate", "ref": 7, "of": "1" }),
        },
        Step {
            legacy: "tasqx_cancel_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 4 }),
            new_args: |_| json!({ "action": "cancel", "ref": 4 }),
        },
        Step {
            legacy: "tasqx_reopen_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 4 }),
            new_args: |_| json!({ "action": "reopen", "ref": 4 }),
        },
        // annotations
        Step {
            legacy: "tasqx_annotate_task",
            new: "tasqx_annotate_task",
            legacy_args: |_| json!({ "ref": 1, "body": "second note" }),
            new_args: |_| json!({ "action": "add", "ref": 1, "body": "second note" }),
        },
        Step {
            legacy: "tasqx_update_annotation",
            new: "tasqx_annotate_task",
            legacy_args: |e| json!({ "ref": 1, "annotation_id": ann(e), "body": "edited" }),
            new_args: |e| json!({ "action": "update", "ref": 1, "annotation_id": ann(e), "body": "edited" }),
        },
        Step {
            legacy: "tasqx_move_annotation",
            new: "tasqx_annotate_task",
            legacy_args: |e| json!({ "ref": 1, "annotation_id": ann(e), "to": 2 }),
            new_args: |e| json!({ "action": "move", "ref": 1, "annotation_id": ann(e), "to": "2" }),
        },
        Step {
            legacy: "tasqx_remove_annotation",
            new: "tasqx_remove",
            legacy_args: |e| json!({ "ref": 2, "annotation_id": ann(e) }),
            new_args: |e| json!({ "object": "annotation", "ref": 2, "id": ann(e) }),
        },
        // time and claims
        Step {
            legacy: "tasqx_claim_task",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "actor": "me" }),
            new_args: |_| json!({ "action": "claim", "ref": 2, "actor": "me" }),
        },
        Step {
            legacy: "tasqx_release_task",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "actor": "me" }),
            new_args: |_| json!({ "action": "release", "ref": 2, "actor": "me" }),
        },
        Step {
            legacy: "tasqx_start_timer",
            new: "tasqx_start_task",
            legacy_args: |_| json!({ "ref": 2, "actor": "me" }),
            new_args: |_| json!({ "ref": 2, "actor": "me" }),
        },
        Step {
            legacy: "tasqx_stop_timer",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "actor": "me" }),
            new_args: |_| json!({ "action": "stop", "ref": 2, "actor": "me" }),
        },
        Step {
            legacy: "tasqx_adjust_tracked",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "delta": "+10m", "reason": "forgot" }),
            new_args: |_| json!({ "action": "adjust_tracked", "ref": 2, "delta": "+10m", "reason": "forgot" }),
        },
        Step {
            legacy: "tasqx_add_tokens",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "input_tokens": 10, "output_tokens": 5, "model": "m", "tool": "t" }),
            new_args: |_| json!({ "action": "add_tokens", "ref": 2, "tokens": { "input_tokens": 10, "output_tokens": 5, "model": "m", "tool": "t" } }),
        },
        Step {
            legacy: "tasqx_complete_task",
            new: "tasqx_complete_task",
            legacy_args: |_| json!({ "ref": 3, "total_tokens": 99, "tool": "t" }),
            new_args: |_| json!({ "ref": 3, "tokens": { "total_tokens": 99, "tool": "t" } }),
        },
        Step {
            legacy: "tasqx_add_task",
            new: "tasqx_add_task",
            legacy_args: |_| json!({ "title": "later", "estimate": "1h", "wait": "2027-01-01" }),
            new_args: |_| json!({ "title": "later", "set": { "estimate": "1h", "wait": "2027-01-01" } }),
        },
        // memory, notes, projects
        Step {
            legacy: "tasqx_add_memory",
            new: "tasqx_memory",
            legacy_args: |_| json!({ "title": "t2", "body": "b2" }),
            new_args: |_| json!({ "action": "add", "title": "t2", "body": "b2" }),
        },
        Step {
            legacy: "tasqx_update_memory",
            new: "tasqx_memory",
            legacy_args: |e| json!({ "id": doc(e), "body": "b3" }),
            new_args: |e| json!({ "action": "update", "id": doc(e), "body": "b3" }),
        },
        Step {
            legacy: "tasqx_remove_memory",
            new: "tasqx_remove",
            legacy_args: |e| json!({ "id": doc(e) }),
            new_args: |e| json!({ "object": "memory", "id": doc(e) }),
        },
        Step {
            legacy: "tasqx_add_note",
            new: "tasqx_note",
            legacy_args: |_| json!({ "body": "third" }),
            new_args: |_| json!({ "action": "add", "body": "third" }),
        },
        Step {
            legacy: "tasqx_update_note",
            new: "tasqx_note",
            legacy_args: |e| json!({ "id": note(e), "body": "third, edited" }),
            new_args: |e| json!({ "action": "update", "id": note(e), "body": "third, edited" }),
        },
        Step {
            legacy: "tasqx_promote_note",
            new: "tasqx_note",
            legacy_args: |e| json!({ "id": note(e), "to": "task" }),
            new_args: |e| json!({ "action": "promote", "id": note(e), "to": "task" }),
        },
        Step {
            legacy: "tasqx_remove_note",
            new: "tasqx_remove",
            legacy_args: |e| json!({ "id": note(e) }),
            new_args: |e| json!({ "object": "note", "id": note(e) }),
        },
        Step {
            legacy: "tasqx_create_project",
            new: "tasqx_project",
            legacy_args: |_| json!({ "name": "q" }),
            new_args: |_| json!({ "action": "create", "name": "q" }),
        },
    ];
    for (i, s) in steps.iter().enumerate() {
        let id = i as i64 + 10;
        let ra = call(&sa, id, s.legacy, (s.legacy_args)(&a));
        let rb = call(&sb, id, s.new, (s.new_args)(&b));
        assert!(!is_error(&ra), "{} failed: {ra}", s.legacy);
        let (ta, tb) = (normalize(&text_of(&ra)), normalize(&text_of(&rb)));
        assert_eq!(ta, tb, "{} vs {}: answers differ", s.legacy, s.new);
        assert_eq!(
            events(&a),
            events(&b),
            "{} vs {}: events differ",
            s.legacy,
            s.new
        );
    }
}
