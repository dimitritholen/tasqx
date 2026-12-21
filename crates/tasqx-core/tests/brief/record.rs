//! The task half of a brief: the task as `task.get` returns it, the tasks it waits
//! for and blocks, and the envelope around the answer.

use crate::brief;
use crate::common::{add_with as add, call, engine};
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

#[test]
fn the_brief_carries_the_task_in_the_shape_task_get_returns() {
    let e = engine();
    let a = add(&e, "Ship the release notes", json!({ "priority": "H" }));
    call(
        &e,
        "annotation.add",
        json!({ "ref": a, "body": "acceptance: the notes name every breaking change" }),
    )
    .expect("annotate");

    let out = brief(&e, a);
    let got = call(&e, "task.get", json!({ "ref": a })).expect("task.get");
    // Not a subset and not a reshaping: the same object, so a caller that
    // already knows how to read `task.get` needs to learn nothing new, and the
    // D49 renderer can be pointed straight at it.
    assert_eq!(out["task"], got, "the task half is `task.get`, verbatim");
    assert_eq!(out["task"]["short_id"], a);
    assert_eq!(out["task"]["annotations"][0]["body"].as_str().unwrap(), {
        "acceptance: the notes name every breaking change"
    });
}

/// D220: the task half pages exactly as `task.get` does, so a long history has
/// a smaller answer to ask for. The page is `task.get`'s own under the same
/// two arguments — newest first, `annotations_total` and the next offset
/// naming the rest — and absent arguments still mean the whole history.
#[test]
fn the_task_half_takes_task_gets_annotation_page() {
    let e = engine();
    let a = add(&e, "Ship the release notes", json!({}));
    for i in 0..5 {
        call(
            &e,
            "annotation.add",
            json!({ "ref": a, "body": format!("note {i}") }),
        )
        .expect("annotate");
    }

    let page = json!({ "ref": a, "annotations_limit": 2, "annotations_offset": 1 });
    let out = call(&e, "task.brief", page.clone()).expect("a paged brief");
    let got = call(&e, "task.get", page).expect("task.get");
    assert_eq!(out["task"], got, "the same page `task.get` answers");
    let bodies: Vec<&str> = out["task"]["annotations"]
        .as_array()
        .expect("annotations")
        .iter()
        .map(|n| n["body"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(bodies, ["note 2", "note 3"], "one back from the newest");
    assert_eq!(out["task"]["annotations_total"], 5);
    assert_eq!(out["task"]["annotations_next_offset"], 3);

    let whole = brief(&e, a);
    assert_eq!(
        whole["task"]["annotations"].as_array().map(Vec::len),
        Some(5)
    );
    assert_eq!(whole["task"]["annotations_next_offset"], Value::Null);
}

// ---- the neighbourhood ----------------------------------------------------

#[test]
fn a_prerequisite_arrives_with_its_newest_annotation() {
    let e = engine();
    let upstream = add(&e, "Freeze the JSON envelope", json!({}));
    let downstream = add(&e, "Write the conformance suite", json!({}));
    call(
        &e,
        "dependency.add",
        json!({ "ref": downstream, "depends_on": upstream }),
    )
    .expect("dep");
    call(
        &e,
        "annotation.add",
        json!({ "ref": upstream, "body": "first pass, superseded" }),
    )
    .expect("note 1");
    call(
        &e,
        "annotation.add",
        json!({ "ref": upstream, "body": "froze it: the floor derives from PARAMS, not a list" }),
    )
    .expect("note 2");
    call(&e, "task.done", json!({ "ref": upstream })).expect("done");

    let n = &brief(&e, downstream)["neighbourhood"];
    let dep = &n["depends_on"][0];
    assert_eq!(dep["short_id"], upstream);
    assert_eq!(dep["title"], "Freeze the JSON envelope");
    assert_eq!(dep["status"], "done");
    // The prerequisite's outcome is the one field in the neighbourhood worth
    // the bytes: it is what the upstream task decided, and reading it used to
    // cost a second `task.get` the agent usually did not make.
    assert_eq!(
        dep["annotation"]["body"], "froze it: the floor derives from PARAMS, not a list",
        "the NEWEST note, not the first"
    );
}

#[test]
fn a_prerequisite_with_nothing_written_on_it_says_so_rather_than_being_dropped() {
    let e = engine();
    let upstream = add(&e, "silent prerequisite", json!({}));
    let downstream = add(&e, "the dependent", json!({}));
    call(
        &e,
        "dependency.add",
        json!({ "ref": downstream, "depends_on": upstream }),
    )
    .expect("dep");

    let dep = &brief(&e, downstream)["neighbourhood"]["depends_on"][0];
    assert_eq!(dep["short_id"], upstream);
    assert!(
        dep["annotation"].is_null(),
        "an unannotated prerequisite is still a prerequisite"
    );
}

#[test]
fn what_the_task_blocks_carries_no_annotation() {
    let e = engine();
    let upstream = add(&e, "the blocker", json!({}));
    let downstream = add(&e, "the dependent", json!({}));
    call(
        &e,
        "dependency.add",
        json!({ "ref": downstream, "depends_on": upstream }),
    )
    .expect("dep");
    call(
        &e,
        "annotation.add",
        json!({ "ref": downstream, "body": "context nobody starting the blocker needs" }),
    )
    .expect("note");

    let blocks = &brief(&e, upstream)["neighbourhood"]["blocks"][0];
    assert_eq!(blocks["short_id"], downstream);
    assert_eq!(blocks["title"], "the dependent");
    // The stored lifecycle status. "Blocked" is a derived property of having an
    // unresolved dependency, not one of the five states, and `task.get` already
    // carries it as its own boolean.
    assert_eq!(blocks["status"], "pending");
    // Deliberately absent: an agent starting work needs what was decided
    // UPSTREAM, not what it is about to unblock — and `task.done` already
    // reports the downstream direction at the moment that direction matters.
    assert!(
        blocks.get("annotation").is_none(),
        "the forward direction is title and status only: {blocks}"
    );
}

/// The neighbourhood and the detail name one row the same way.
///
/// This is a consistency assertion, not a proof of the derivation: D29's
/// `backlog`/`pending` swap only diverges from the stored column once TIME has
/// passed without a write (a task stored `backlog` whose `wait` is now behind
/// it), and at `task.add` the two already agree — so the divergence is not
/// constructible here without controlling the clock. The neighbourhood reads
/// through `map_task_row_at` anyway, because status is a read surface (D28) and
/// the time-dependent case is real even though this test cannot reach it.
#[test]
fn a_neighbour_names_its_status_the_way_the_detail_does() {
    let e = engine();
    let upstream = add(&e, "not yet", json!({ "wait": "in 30 days" }));
    let downstream = add(&e, "the dependent", json!({}));
    call(
        &e,
        "dependency.add",
        json!({ "ref": downstream, "depends_on": upstream }),
    )
    .expect("dep");

    let dep = &brief(&e, downstream)["neighbourhood"]["depends_on"][0];
    assert_eq!(dep["status"], "backlog");
    let got = call(&e, "task.get", json!({ "ref": upstream })).expect("task.get");
    assert_eq!(
        dep["status"], got["status"],
        "the brief and the detail name one row the same way"
    );
}

// ---- the envelope ---------------------------------------------------------

#[test]
fn an_unknown_ref_is_not_found() {
    let e = engine();
    let err = call(&e, "task.brief", json!({ "ref": 404 })).expect_err("no such task");
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[test]
fn a_param_the_method_does_not_read_is_refused_at_dispatch() {
    let e = engine();
    let t = add(&e, "a task", json!({}));
    let err = call(&e, "task.brief", json!({ "ref": t, "explain": true }))
        .expect_err("D31: the params gate refuses a key the method does not accept");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// D227: the one write a brief makes is a single `briefed` event, once per
/// task, and it touches no task row.
#[test]
fn the_brief_writes_one_briefed_event_and_no_task_data() {
    let e = engine();
    let t = add(&e, "a task", json!({}));
    let ops = |e: &Engine| -> Vec<String> {
        call(e, "event.list", json!({})).expect("events")["events"]
            .as_array()
            .expect("events array")
            .iter()
            .map(|v| v["op"].as_str().unwrap().to_string())
            .collect()
    };
    let before = ops(&e);
    let rev = call(&e, "task.get", json!({ "ref": t })).unwrap()["rev"].clone();
    brief(&e, t);
    brief(&e, t);
    let after = ops(&e);
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    assert_eq!(after.iter().filter(|o| *o == "briefed").count(), 1);
    assert_eq!(
        call(&e, "task.get", json!({ "ref": t })).unwrap()["rev"],
        rev
    );
}
