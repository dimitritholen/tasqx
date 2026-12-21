//! Annotations: on a task, on their own, and once removed.

use super::{f, n, o, FieldDoc, MethodShape};

/// `task.get`'s page of notes — its rows can carry D148's cut markers.
pub const TASK_ANNOTATIONS: &[FieldDoc] = &[f(
    "annotations",
    "array",
    "The notes on this task, oldest first within the page. Pages are counted back from the newest note, so `annotations_offset: 0` is the most recent page.",
)];

/// What `task.get` says about the history it did NOT return — paging, not a
/// property of the task or of any note.
pub(crate) const ANNOTATION_PAGING: &[FieldDoc] = &[
    f(
        "annotations_total",
        "integer",
        "How many notes the task has, whether or not this page carries them all.",
    ),
    f(
        "annotations_offset",
        "integer",
        "How many notes this page skipped.",
    ),
    n(
        "annotations_next_offset",
        "integer",
        "The offset of the next page of notes; null on the last one.",
    ),
];

/// The notes a task once carried and no longer does (D113).
pub const TASK_ANNOTATIONS_REMOVED: &[FieldDoc] = &[
    f("annotations_removed", "array", "One tombstone per scrubbed note (D113) — id and instant, never the text. Excluded from `annotations` and its total."),
];

/// One annotation.
pub const ANNOTATION_ROW: &[FieldDoc] = &[
    f(
        "id",
        "string",
        "The note's uuid — what `annotation.remove` takes, as does a unique prefix of 8+ characters or its 1-based position on the task (D211).",
    ),
    f(
        "body",
        "string",
        "The note, stored verbatim (D41). `task.get` and `task.brief` given `max_body_bytes` return a prefix of a longer body and mark it with `body_truncated` and `body_bytes` (D148).",
    ),
    f("created", "string", "When the note was written."),
];

/// D148's cut markers, present only on a body this response truncated.
pub const ANNOTATION_CAP: &[FieldDoc] = &[
    o("body_bytes", "integer", "The body's real size in bytes. Present only on a body this response cut (D148)."),
    o("body_truncated", "boolean", "Present and true only on a body this response cut, so \"was this cut?\" stays a presence question."),
];

/// What `annotation.remove` left behind (D113): the id and the instant, never the text.
pub const TOMBSTONE_ROW: &[FieldDoc] = &[
    f("id", "string", "The scrubbed note's id."),
    f(
        "removed",
        "string",
        "When it was scrubbed. Never the text — that is the point of the method.",
    ),
];

/// `annotation.add`'s result.
pub const R_ANNOTATION_ADD: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f(
        "annotation",
        "object",
        "The note as stored, echoed back so a caller can see its bytes survived.",
    ),
];

/// `annotation.remove`'s result.
pub const R_ANNOTATION_REMOVE: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f(
        "removed",
        "object",
        "The tombstone: the id and the instant, never the text (D113).",
    ),
];

/// `annotation.update`'s result.
pub const R_ANNOTATION_UPDATE: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts and the CLI prints.",
    ),
    f(
        "annotation",
        "object",
        "The note as it now stands: the same id and `created`, the new body (D165).",
    ),
    f("_rev", "integer", "The task's revision counter after the edit. Send it back as `expected_rev` to make the next change conditional."),
];

/// The task a moved note landed on.
pub(crate) const MOVED_TO_ROW: &[FieldDoc] = &[
    f("short_id", "integer", "The destination task's short id."),
    f("title", "string", "The destination task's title."),
];

/// `annotation.move`'s result.
pub const R_ANNOTATION_MOVE: &[FieldDoc] = &[
    f(
        "short_id",
        "integer",
        "The short id of the task the note was on — the `ref` you sent.",
    ),
    f(
        "annotation",
        "object",
        "The note as it now stands: the same id, body and `created` (D211).",
    ),
    f(
        "to",
        "object",
        "The task it is on now: `{short_id, title}`.",
    ),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "annotation.add",
        &[
            ("result", R_ANNOTATION_ADD),
            ("result.annotation", ANNOTATION_ROW),
        ],
    ),
    (
        "annotation.remove",
        &[
            ("result", R_ANNOTATION_REMOVE),
            ("result.removed", TOMBSTONE_ROW),
        ],
    ),
    (
        "annotation.update",
        &[
            ("result", R_ANNOTATION_UPDATE),
            ("result.annotation", ANNOTATION_ROW),
        ],
    ),
    (
        "annotation.move",
        &[
            ("result", R_ANNOTATION_MOVE),
            ("result.annotation", ANNOTATION_ROW),
            ("result.to", MOVED_TO_ROW),
        ],
    ),
];
