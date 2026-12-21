//! Quick-capture notes.

use super::annotations::ANNOTATION_CAP;
use super::{f, n, o, FieldDoc, MethodShape};

/// One note (D241), as `store.export` carries it: the stored row.
pub const NOTE_EXPORT_ROW: &[FieldDoc] = &[
    f("id", "string", "The note's uuid."),
    f("short_id", "integer", "The note's own small number, from a counter tasks do not share — what `note.get` takes beside the uuid."),
    f("body", "string", "The whole body, stored and returned verbatim."),
    n("project", "string", "The project it is filed under, or null."),
    f("status", "string", "`open` or `archived`."),
    n("promoted_to", "string", "Where `note.promote` filed it — `task:<uuid>` or `memory:<uuid>` — or null while it has not been promoted. Terminal: a promoted note stays archived, and a merge keeps the promotion from either side."),
    f("created", "string", "When it was captured."),
    f("modified", "string", "When it last changed."),
    f("_rev", "integer", "The row's revision counter, bumped by every write. Send it back as `expected_rev` to make a change conditional."),
];

/// What a read adds to [`NOTE_EXPORT_ROW`]: derived, never stored, so a
/// backup does not carry it (D241).
pub const NOTE_HAS_LINKS: &[FieldDoc] = &[
    f(
    "has_links",
    "boolean",
    "Whether the body holds an `http://` or `https://` link — derived on every read, the same test `note.list {links: true}` filters on.",
), n(
    "promoted_task_short_id",
    "integer",
    "The short id the task `promoted_to` names holds in this store, read at the call so a renumbered task reads right; null when the note was not promoted to a task or the task is gone.",
)];

/// `note.list`'s result (D241).
pub const R_NOTE_LIST: &[FieldDoc] = &[
    f("count", "integer", "How many notes came back."),
    f("total", "integer", "How many notes match before the page."),
    n(
        "next_offset",
        "integer",
        "The `offset` that fetches the next page; null once nothing is left.",
    ),
    f("notes", "array", "The notes, newest first, bodies whole."),
];

/// `note.remove`'s result (D241).
pub const R_NOTE_REMOVE: &[FieldDoc] = &[
    f("id", "string", "The note that is gone."),
    f(
        "short_id",
        "integer",
        "Its short id, which is never reused.",
    ),
    f(
        "removed",
        "boolean",
        "Always true on success. Removal is permanent and outside `undo`.",
    ),
];

/// `note.promote`'s result (D241).
pub const R_NOTE_PROMOTE: &[FieldDoc] = &[
    f(
        "note",
        "object",
        "The note after the promote: archived, with `promoted_to` naming what it became.",
    ),
    o(
        "task",
        "object",
        "The task it became, on `to: task`; absent on `to: memory`.",
    ),
    o(
        "doc",
        "object",
        "The memory doc it became, on `to: memory`; absent on `to: task`.",
    ),
];

/// The task `note.promote` made.
pub(crate) const NOTE_PROMOTED_TASK: &[FieldDoc] = &[
    f("id", "string", "The task's uuid."),
    f(
        "short_id",
        "integer",
        "The task's short id — the small number every `ref` accepts.",
    ),
    f(
        "title",
        "string",
        "Its title: the one given, or the body's first line cut at 80 characters.",
    ),
    f("status", "string", "Its status, as `task.add` answers it."),
    n(
        "project",
        "string",
        "The project it landed in — the note's, else the store's default — or null.",
    ),
];

/// The memory doc `note.promote` made.
pub(crate) const NOTE_PROMOTED_DOC: &[FieldDoc] = &[
    f("id", "string", "The doc's uuid — what `memory.get` takes."),
    f(
        "title",
        "string",
        "Its title: the one given, or the body's first line cut at 80 characters.",
    ),
    n(
        "project",
        "string",
        "The note's project, which scopes the doc, or null.",
    ),
    f(
        "standing",
        "boolean",
        "Always false: a promoted note is ordinary memory (D156).",
    ),
    f("created", "string", "When it was stored."),
];

/// The shape of each method documented here.
pub(super) const SHAPES: &[MethodShape] = &[
    (
        "note.add",
        &[("result", NOTE_EXPORT_ROW), ("result", NOTE_HAS_LINKS)],
    ),
    (
        "note.update",
        &[("result", NOTE_EXPORT_ROW), ("result", NOTE_HAS_LINKS)],
    ),
    (
        "note.get",
        &[
            ("result", NOTE_EXPORT_ROW),
            ("result", NOTE_HAS_LINKS),
            ("result", ANNOTATION_CAP),
        ],
    ),
    (
        "note.list",
        &[
            ("result", R_NOTE_LIST),
            ("result.notes[]", NOTE_EXPORT_ROW),
            ("result.notes[]", NOTE_HAS_LINKS),
            ("result.notes[]", ANNOTATION_CAP),
        ],
    ),
    ("note.remove", &[("result", R_NOTE_REMOVE)]),
    (
        "note.promote",
        &[
            ("result", R_NOTE_PROMOTE),
            ("result.note", NOTE_EXPORT_ROW),
            ("result.note", NOTE_HAS_LINKS),
            ("result.task", NOTE_PROMOTED_TASK),
            ("result.doc", NOTE_PROMOTED_DOC),
        ],
    ),
];
