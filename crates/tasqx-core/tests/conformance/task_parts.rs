//! What hangs on one task, its tags, annotations, checks, tokens and git
//! references: the frozen answers.

use crate::task_rows::{ANNOTATION, MEASUREMENT, TASK_CHECK};
use crate::vocabulary::{nul, req, req_of, Field, Shape, Ty};

const TOKEN_BUCKETS_ROW: &[Field] = &[
    req("input_tokens", Ty::Int),
    req("output_tokens", Ty::Int),
    req("cache_read_tokens", Ty::Int),
    req("cache_creation_tokens", Ty::Int),
];
const TOKEN_BUCKETS: Shape = &[TOKEN_BUCKETS_ROW];
pub(super) const R_TAG_ADD: Shape = &[&[req("short_id", Ty::Int), req("tags", Ty::Array)]];
pub(super) const R_TAG_REMOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req("tags", Ty::Array),
    req("removed", Ty::Array),
]];
pub(super) const R_ANNOTATION_ADD: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("annotation", Ty::Object, ANNOTATION),
]];

/// `annotation.remove`'s answer (D113) names the id and the removal instant,
/// never the body: echoing the scrubbed text back would recreate, in an API
/// response, the exact leak the method exists to close.
pub(super) const R_ANNOTATION_REMOVE: Shape = &[&[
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
pub(super) const R_ANNOTATION_UPDATE: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("annotation", Ty::Object, ANNOTATION),
    req("_rev", Ty::Int),
]];

/// `annotation.move`'s answer (D211): the note as it now stands and the task
/// it landed on.
pub(super) const R_ANNOTATION_MOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("annotation", Ty::Object, ANNOTATION),
    req_of(
        "to",
        Ty::Object,
        &[&[req("short_id", Ty::Int), req("title", Ty::Str)]],
    ),
]];
pub(super) const R_TOKEN_ADD: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("measurement", Ty::Object, MEASUREMENT),
]];

/// `token.remove`'s answer echoes the measurement that is now gone — the same
/// object `token.add` hands back, under the name that says so (#210).
pub(super) const R_TOKEN_REMOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("removed", Ty::Object, MEASUREMENT),
]];
const RECOMPUTE_ROW: &[Field] = &[
    req("task", Ty::Int),
    req("action", Ty::Str),
    req_of("before", Ty::Object, TOKEN_BUCKETS),
    req_of("after", Ty::Object, TOKEN_BUCKETS),
];
pub(super) const R_TOKENS_RECOMPUTE: Shape = &[&[
    req("dry_run", Ty::Bool),
    req_of("tasks", Ty::Array, &[RECOMPUTE_ROW]),
    req_of(
        "totals",
        Ty::Object,
        &[&[req("before", Ty::Int), req("after", Ty::Int)]],
    ),
]];
pub(super) const R_GIT_EVENT: Shape = &[&[
    req("changed", Ty::Bool),
    req("event", Ty::Str),
    req("short_id", Ty::Int),
    req("title", Ty::Str),
    req("status", Ty::Str),
    nul("transition", Ty::Str),
    nul("note", Ty::Str),
    nul("reason", Ty::Str),
]];
pub(super) const R_CHECK_ADD: Shape = &[&[
    req("short_id", Ty::Int),
    req_of("check", Ty::Object, &[TASK_CHECK]),
]];
pub(super) const R_CHECK_SET: Shape = &[&[
    req("short_id", Ty::Int),
    req("check_id", Ty::Str),
    req("state", Ty::Str),
]];
pub(super) const R_CHECK_REMOVE: Shape = &[&[
    req("short_id", Ty::Int),
    req("check_id", Ty::Str),
    req("removed", Ty::Bool),
]];
