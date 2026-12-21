//! What hangs on one task, its tags, annotations, checks, tokens and git
//! references: the frozen answers.

use crate::case::{case, plain_task, self_report, Case};
use crate::task_rows::{ANNOTATION, MEASUREMENT, TASK_CHECK};
use crate::vocabulary::{nul, req, req_of, Field, Shape, Ty};
use serde_json::json;

const TOKEN_BUCKETS_ROW: &[Field] = &[
    req("input_tokens", Ty::Int),
    req("output_tokens", Ty::Int),
    req("cache_read_tokens", Ty::Int),
    req("cache_creation_tokens", Ty::Int),
];
const TOKEN_BUCKETS: Shape = &[TOKEN_BUCKETS_ROW];
const R_TAG_ADD: Shape = &[&[req("short_id", Ty::Int), req("tags", Ty::Array)]];
const R_TAG_REMOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req("tags", Ty::Array),
    req("removed", Ty::Array),
]];
const R_ANNOTATION_ADD: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("annotation", Ty::Object, ANNOTATION),
]];

/// `annotation.remove`'s answer (D113) names the id and the removal instant,
/// never the body: echoing the scrubbed text back would recreate, in an API
/// response, the exact leak the method exists to close.
const R_ANNOTATION_REMOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req_of(
        "removed",
        Ty::Object,
        &[&[req("id", Ty::Str), req("removed", Ty::Str)]],
    ),
]];

/// `annotation.update`'s answer (D165): the note as it now stands — same id
/// and `created`, new body — and the task's `_rev` after the edit, the value a
/// caller sends back as `expected_rev` next time.
const R_ANNOTATION_UPDATE: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("annotation", Ty::Object, ANNOTATION),
    req("_rev", Ty::Int),
]];

/// `annotation.move`'s answer (D211): the note as it now stands and the task
/// it landed on.
const R_ANNOTATION_MOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("annotation", Ty::Object, ANNOTATION),
    req_of(
        "to",
        Ty::Object,
        &[&[req("short_id", Ty::Int), req("title", Ty::Str)]],
    ),
]];
const R_TOKEN_ADD: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("measurement", Ty::Object, MEASUREMENT),
]];

/// `token.remove`'s answer echoes the measurement that is now gone — the same
/// object `token.add` hands back, under the name that says so (#210).
const R_TOKEN_REMOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("removed", Ty::Object, MEASUREMENT),
]];
const RECOMPUTE_ROW: &[Field] = &[
    req("task", Ty::Int),
    req("action", Ty::Str),
    req_of("before", Ty::Object, TOKEN_BUCKETS),
    req_of("after", Ty::Object, TOKEN_BUCKETS),
];
const R_TOKENS_RECOMPUTE: Shape = &[&[
    req("dry_run", Ty::Bool),
    req_of("tasks", Ty::Array, &[RECOMPUTE_ROW]),
    req_of(
        "totals",
        Ty::Object,
        &[&[req("before", Ty::Int), req("after", Ty::Int)]],
    ),
]];
const R_GIT_EVENT: Shape = &[&[
    req("changed", Ty::Bool),
    req("event", Ty::Str),
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("status", Ty::Str),
    nul("transition", Ty::Str),
    nul("note", Ty::Str),
    nul("reason", Ty::Str),
]];
const R_CHECK_ADD: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("check", Ty::Object, &[TASK_CHECK]),
]];
const R_CHECK_SET: Shape = &[&[
    req("short_id", Ty::Int),
    req("check_id", Ty::Str),
    req("state", Ty::Str),
]];
const R_CHECK_REMOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req("check_id", Ty::Str),
    req("removed", Ty::Bool),
]];

pub(super) const CASES: &[Case] = &[
    case(
        "tag.add",
        "the response carries the task's FULL tag set",
        |e| {
            plain_task(e);
            json!({ "ref": 1, "tags": ["blocking"] })
        },
        R_TAG_ADD,
    ),
    case(
        "tag.remove",
        "the full set plus what came off (D52)",
        |e| {
            e.task_add(&json!({ "title": "tagged", "tags": ["a", "b"] }))
                .expect("add");
            json!({ "ref": 1, "tags": ["a"] })
        },
        R_TAG_REMOVE,
    ),
    case(
        "annotation.add",
        "the note comes back with its id and timestamp",
        |e| {
            plain_task(e);
            json!({ "ref": 1, "body": "a note worth keeping" })
        },
        R_ANNOTATION_ADD,
    ),
    case(
        "annotation.remove",
        "the answer names the id and when it went — never the scrubbed body (D113)",
        |e| {
            plain_task(e);
            let added = e
                .annotation_add(&json!({ "ref": 1, "body": "a secret pasted by mistake" }))
                .expect("add");
            json!({ "ref": 1, "annotation_id": added["annotation"]["id"], "expected_rev": 2 })
        },
        R_ANNOTATION_REMOVE,
    ),
    case(
        "annotation.update",
        "the corrected note comes back under its own id and timestamp (D165)",
        |e| {
            plain_task(e);
            let added = e
                .annotation_add(&json!({ "ref": 1, "body": "a wrong sentence" }))
                .expect("add");
            json!({
                "ref": 1,
                "annotation_id": added["annotation"]["id"],
                "body": "the right sentence",
            })
        },
        R_ANNOTATION_UPDATE,
    ),
    case(
        "annotation.move",
        "the note comes back under its own id, with the task it now sits on (D211)",
        |e| {
            plain_task(e);
            e.task_add(&json!({ "title": "the right task" }))
                .expect("second task");
            let added = e
                .annotation_add(&json!({ "ref": 1, "body": "written on the wrong task" }))
                .expect("add");
            json!({ "ref": 1, "annotation_id": added["annotation"]["id"], "to": 2 })
        },
        R_ANNOTATION_MOVE,
    ),
    case(
        "token.add",
        "one self-report measurement",
        |e| {
            plain_task(e);
            self_report(1)
        },
        R_TOKEN_ADD,
    ),
    case(
        "token.remove",
        "an existing self-report measurement, by id",
        |e| {
            plain_task(e);
            let added = e.token_add(&self_report(1)).expect("measurement");
            json!({ "measurement_id": added["measurement"]["id"] })
        },
        R_TOKEN_REMOVE,
    ),
    case(
        "tokens.recompute",
        "the safe default (dry_run) over one stored log-parse row",
        |e| {
            plain_task(e);
            e.task_done(&json!({ "ref": 1 })).expect("done");
            e.token_add(&json!({
                "ref": 1,
                "tool": "claude-code",
                "source": "log-parse",
                "input_tokens": 10,
                "output_tokens": 5,
                "cache_read_tokens": 0,
                "cache_creation_tokens": 0,
                "confidence": "low",
            }))
            .expect("log-parse row");
            json!({})
        },
        R_TOKENS_RECOMPUTE,
    ),
    case(
        "check.add",
        "a task gaining its first acceptance criterion",
        |e| {
            plain_task(e);
            json!({ "ref": 1, "body": "the notes name every breaking change" })
        },
        R_CHECK_ADD,
    ),
    case(
        "check.set",
        "one criterion marked passed, with its citation",
        |e| {
            plain_task(e);
            let added = e
                .check_add(&json!({ "ref": 1, "body": "the suite is green" }))
                .expect("check");
            json!({
                "ref": 1,
                "check_id": added["check"]["id"],
                "state": "passed",
                "evidence": "cargo test --workspace: 0 failed"
            })
        },
        R_CHECK_SET,
    ),
    case(
        "git.event",
        "a merged PR on a task with no checks, which completes it",
        |e| {
            plain_task(e);
            json!({
                "event": "merged", "branch": "task/1-x",
                "pr": "https://github.com/o/r/pull/7", "sha": "abc1234"
            })
        },
        R_GIT_EVENT,
    ),
    case(
        "check.remove",
        "a criterion that was the wrong thing to ask",
        |e| {
            plain_task(e);
            let added = e
                .check_add(&json!({ "ref": 1, "body": "wrong criterion" }))
                .expect("check");
            json!({ "ref": 1, "check_id": added["check"]["id"], "expected_rev": 2 })
        },
        R_CHECK_REMOVE,
    ),
];
