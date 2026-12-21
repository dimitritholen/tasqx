//! Params are read strictly: a wrong type, an unknown key and a bad import field
//! are refused by name (H1).

use crate::common::engine;
use serde_json::json;
use tasqx_core::{dispatch, ErrorCode};

// ---- H1: a present param of the wrong JSON type is refused, not ignored -----

/// THE BLOCKER, and the reason this whole family is one decision rather than
/// ten fixes: `expected_rev` was read with `.and_then(Value::as_i64)`, so a
/// stringified number — exactly what a JavaScript client sends — made the
/// optimistic-concurrency guard evaporate and the write proceed. A guard that
/// fails open is worse than no guard, because the caller believes it holds.
#[test]
fn a_stringified_expected_rev_conflicts_rather_than_overwriting() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "original" })).unwrap()["short_id"].clone();
    e.task_modify(&json!({ "ref": sid, "set": { "title": "bump" } }))
        .unwrap();

    let err = e
        .task_modify(&json!({ "ref": sid, "set": { "title": "LOST UPDATE" }, "expected_rev": "1" }))
        .expect_err("a stringified expected_rev must not silently skip the guard");
    assert_eq!(err.code, ErrorCode::BadRequest, "got {err:?}");
    assert!(
        err.message.contains("expected_rev"),
        "message must name the param: {}",
        err.message
    );

    // The write must not have landed.
    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(got["title"], "bump", "the stale write overwrote the title");
    assert_eq!(got["_rev"], 1_i64 + 1);
}

/// An integer `expected_rev` keeps working on both sides — the guard must not
/// become stricter about the type it was always documented to take.
#[test]
fn an_integer_expected_rev_still_guards_and_still_passes() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_modify(&json!({ "ref": sid, "set": { "title": "two" } }))
        .unwrap();

    let stale = e
        .task_modify(&json!({ "ref": sid, "set": { "title": "x" }, "expected_rev": 1 }))
        .expect_err("stale rev must conflict");
    assert_eq!(stale.code, ErrorCode::Conflict);

    e.task_modify(&json!({ "ref": sid, "set": { "title": "three" }, "expected_rev": 2 }))
        .expect("a matching expected_rev must still succeed");
}

/// Every other instance of the same shape, driven through the real handlers.
/// Each pair is (method, params) where the params carry ONE wrong-typed value;
/// each must be a `bad_request` naming that param rather than a silent default.
#[test]
fn a_wrong_typed_param_is_a_bad_request_naming_it() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let cases: Vec<(&str, serde_json::Value, &str)> = vec![
        // A non-string filter used to become the EMPTY filter, matching everything.
        ("task.list", json!({ "filter": 5 }), "filter"),
        ("report.summary", json!({ "filter": true }), "filter"),
        // A limit of the wrong type used to be dropped, returning every row.
        ("task.list", json!({ "limit": "2" }), "limit"),
        ("task.list", json!({ "limit": -1 }), "limit"),
        ("task.list", json!({ "limit": 2.7 }), "limit"),
        ("event.list", json!({ "limit": "5" }), "limit"),
        // `sort:"urgency"` (a bare string) used to leave the rows unsorted.
        ("task.list", json!({ "sort": "urgency" }), "sort"),
        // A non-string group_by used to fall back to the first summary key.
        ("report.summary", json!({ "group_by": 3 }), "group_by"),
        // "true" is not true: these three all silently meant `false`.
        (
            "project.list",
            json!({ "include_archived": "true" }),
            "include_archived",
        ),
        ("task.start", json!({ "ref": sid, "keep": "yes" }), "keep"),
        ("report.summary", json!({ "all": 1 }), "all"),
        // opt_str_array dropped a non-array, a non-string entry and an empty
        // string — and its two callers disagreed about which of those mattered.
        ("task.add", json!({ "title": "x", "tags": "home" }), "tags"),
        (
            "task.add",
            json!({ "title": "x", "tags": ["ok", 7] }),
            "tags",
        ),
        (
            "task.add",
            json!({ "title": "x", "tags": ["ok", ""] }),
            "tags",
        ),
        ("tag.add", json!({ "ref": sid, "tags": "home" }), "tags"),
        ("tag.add", json!({ "ref": sid, "tags": [7] }), "tags"),
        // A non-string ref, and a non-object `set`.
        ("task.modify", json!({ "ref": sid, "set": [] }), "set"),
        ("store.import", json!({ "tasks": {} }), "tasks"),
    ];

    for (method, params, key) in cases {
        let err = dispatch(&e, method, &params)
            .err()
            .unwrap_or_else(|| panic!("{method} {params} must be refused, not silently defaulted"));
        assert_eq!(
            err.code,
            ErrorCode::BadRequest,
            "{method} {params} => {err:?}"
        );
        assert!(
            err.message.contains(key),
            "{method} {params}: message must name `{key}`, got {}",
            err.message
        );
    }
}

/// Absent must stay absent. A stricter gate that turned optional params into
/// required ones would break every existing caller, so the defaults are pinned.
#[test]
fn an_absent_param_keeps_its_default() {
    let e = engine();
    e.task_add(&json!({ "title": "a" })).unwrap();
    let sid = e.task_add(&json!({ "title": "b" })).unwrap()["short_id"].clone();

    assert_eq!(e.task_list(&json!({})).unwrap()["count"], 2);
    e.task_start(&json!({ "ref": sid })).expect("keep absent");
    e.project_list(&json!({})).expect("include_archived absent");
    e.report_summary(&json!({})).expect("group_by/all absent");
    e.event_list(&json!({})).expect("limit absent");
    e.task_modify(&json!({ "ref": sid, "set": { "title": "b2" } }))
        .expect("expected_rev absent");
    // An explicit null is how a JS client spells "no value" — still absent.
    e.task_modify(&json!({ "ref": sid, "set": { "title": "b3" }, "expected_rev": null }))
        .expect("an explicit null expected_rev stays absent");
    assert_eq!(e.task_list(&json!({ "limit": null })).unwrap()["count"], 2);
}

/// D33. A misspelled params key was accepted and silently ignored, which on a
/// WRITE discards intent unfalsifiably: `task.add {"prioritee":"H"}` answered
/// `ok:true` and created a task with `priority: null`, and nothing anywhere
/// recorded that a priority had been asked for. Reads were the same story one
/// step milder (`limitt` returned an unlimited page that looks exactly like a
/// limited one).
///
/// Enforced at `dispatch`, the one seam every surface shares, so no method can
/// forget to check — the D31 "structurally unrepresentable" move applied to the
/// key set.
#[test]
fn an_unknown_params_key_is_refused_and_names_itself() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    let sid = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();

    let cases = [
        (
            "task.add",
            json!({ "title": "b", "prioritee": "H" }),
            "prioritee",
            "priority",
        ),
        ("task.list", json!({ "limitt": 2 }), "limitt", "limit"),
        ("event.list", json!({ "bogus": 1 }), "bogus", "limit"),
        (
            "task.modify",
            json!({ "ref": sid, "set": { "title": "x" }, "expect_rev": 1 }),
            "expect_rev",
            "expected_rev",
        ),
        (
            "report.summary",
            json!({ "groupby": "status" }),
            "groupby",
            "group_by",
        ),
        (
            "project.create",
            json!({ "name": "x", "desc": "y" }),
            "desc",
            "description",
        ),
        ("store.export", json!({ "filtr": "" }), "filtr", "filter"),
        (
            "tag.add",
            json!({ "ref": sid, "tag": ["x"] }),
            "tag",
            "tags",
        ),
        (
            "task.start",
            json!({ "ref": sid, "kep": true }),
            "kep",
            "keep",
        ),
        (
            "core.capabilities",
            json!({ "anything": 1 }),
            "anything",
            "no params",
        ),
    ];

    for (method, params, bad, hint) in cases {
        let err = dispatch(&e, method, &params).err().unwrap_or_else(|| {
            panic!("{method} {params}: an unknown key must be refused, not ignored")
        });
        assert_eq!(
            err.code,
            ErrorCode::BadRequest,
            "{method} {params} => {err:?}"
        );
        assert!(
            err.message.contains(bad),
            "message must name `{bad}`: {}",
            err.message
        );
        assert!(
            err.message.contains(hint),
            "message must list the accepted set (expected `{hint}` in it): {}",
            err.message
        );
    }

    // The write really did not happen: the refusal is not cosmetic.
    assert_eq!(e.task_list(&json!({})).unwrap()["count"], 1);
}

/// D12 requires an export from a NEWER tasqx to stay readable by an older
/// binary, so the gate stops at the request surface: `store.import`'s params
/// object IS a data document, and a top-level key this build has never heard of
/// is a future field, not a typo. The required `tasks` key is what keeps that
/// tolerance safe — a misspelled `taskss` is still refused, by absence.
#[test]
fn the_import_document_tolerates_a_future_key_but_still_needs_tasks() {
    let e = engine();
    let payload = json!({
        "tasks": [{ "id": "019f6a0f-99df-7000-8000-000000000001", "short_id": 1, "title": "t" }],
        "dropped_dependencies": 0,
        "exported_by": "tasqx 2.0",
    });
    let r = dispatch(&e, "store.import", &payload).expect("a newer export must stay importable");
    assert_eq!(r["imported"], 1);

    let err = dispatch(&e, "store.import", &json!({ "taskss": [] })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("tasks"), "{}", err.message);
}

/// P1c — every per-task import error must name the task it came from.
///
/// `import_field`'s doc comment states why it exists: import processes many
/// tasks per request, so an error that does not name one does not say which of
/// a thousand exported rows to edit. Three fields — `estimate`, `recurrence`
/// and `remind` — called their extractor OUTSIDE the wrapper, so the PARSE
/// error for those fields kept the prefix while the EMPTY-STRING error for the
/// same field lost it. One field, two error paths, two different answers about
/// which task is broken.
///
/// The field list is DERIVED from `IMPORT_TASK_KEYS` (D30) rather than typed
/// here. A hand-written list is the shape that let three fields skip the
/// wrapper unnoticed in the first place, and it would let the fourth do the
/// same: a new key added to the export gate arrives in this test automatically.
///
/// The assertion is conditional by design — a key whose empty string is
/// legitimately ACCEPTED (or ignored, like the derived ones the gate lists so
/// it can tell "ignored" from "unknown") simply produces no error to inspect,
/// and no exemption list is needed to say so. What is guarded is the
/// implication: IF the field refuses, it names the task. The floor below stops
/// the guard from passing vacuously if a refactor made every field silent.
#[test]
fn every_import_field_error_names_its_task() {
    // `id` is the one recorded exception, and structurally so rather than by
    // taste: it is the value the prefix is BUILT from, so an error about `id`
    // itself has no task name to carry. It says so in its own words instead.
    const NAMES_NO_TASK: &str = "id";

    let mut refused = 0;
    for key in tasqx_core::engine::IMPORT_TASK_KEYS {
        if *key == NAMES_NO_TASK {
            continue;
        }
        let e = engine();
        // A minimal VALID task, with the field under test overwritten by the
        // empty string — the input D35 ruled is a value the caller sent, and
        // the one whose refusal was skipping the wrapper.
        let mut task = json!({ "id": "t1", "short_id": 1, "title": "A" });
        task[*key] = json!("");
        let r = dispatch(&e, "store.import", &json!({ "tasks": [task] }));
        let Err(err) = r else { continue };
        refused += 1;
        assert!(
            err.message.contains("task t1"),
            "`{key}` refused an empty string without naming the task to edit: {}",
            err.message
        );
    }
    // Every text-scanning or table-driven guard's failure mode is matching
    // nothing. At the time of writing thirteen keys refuse; the floor is set
    // below that so adding a permissive key is not a test failure, while
    // gutting the refusals is.
    assert!(
        refused >= 10,
        "expected most import fields to refuse an empty string, got {refused}"
    );
}

/// P1c, the half that pins the fix rather than the symptom: for the three
/// fields that had two error paths, BOTH must carry the prefix.
///
/// The empty-string path was the broken one and the parse path was fine, so a
/// test of either alone agrees with the bug. This is the twin rule: one field,
/// two ways to be wrong, both asserted.
#[test]
fn a_bad_value_and_an_empty_value_name_the_task_alike() {
    for (key, unparseable) in [
        ("estimate", "3 fortnights"),
        ("recurrence", "every blue moon"),
        ("remind", "sometime"),
    ] {
        for value in ["", unparseable] {
            let e = engine();
            let mut task = json!({ "id": "t1", "short_id": 1, "title": "A" });
            task[key] = json!(value);
            let err = dispatch(&e, "store.import", &json!({ "tasks": [task] }))
                .expect_err(&format!("`{key}` = {value:?} must be refused"));
            assert!(
                err.message.contains("task t1"),
                "`{key}` = {value:?} must name the task: {}",
                err.message
            );
            assert!(
                err.message.contains(key),
                "`{key}` = {value:?} must name the field: {}",
                err.message
            );
        }
    }
}
