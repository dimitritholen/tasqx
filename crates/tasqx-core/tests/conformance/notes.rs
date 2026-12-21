//! `note.*`: the frozen answers.

use crate::case::{case, Case};
use crate::task_rows::ANNOTATION_CAP;
use crate::vocabulary::{nul, opt_of, req, req_of, Field, Shape, Ty};
use serde_json::json;

/// D241: one note, as `store.export` carries it — the stored row.
pub(super) const NOTE_EXPORT_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("short_id", Ty::Int),
    req("body", Ty::Str),
    nul("project", Ty::Str),
    req("status", Ty::Str),
    nul("promoted_to", Ty::Str),
    req("created", Ty::Str),
    req("modified", Ty::Str),
    req("_rev", Ty::Int),
];

/// D241: derived on every read, so the export row does not carry it.
const NOTE_HAS_LINKS: &[Field] = &[
    req("has_links", Ty::Bool),
    // Review round 1: the short id `promoted_to`'s task holds here.
    nul("promoted_task_short_id", Ty::Int),
];
const R_NOTE: Shape = &[NOTE_EXPORT_ROW, NOTE_HAS_LINKS];

/// D241 addendum: the two reads that take `max_body_bytes` carry D148's pair.
const R_NOTE_READ: Shape = &[NOTE_EXPORT_ROW, NOTE_HAS_LINKS, ANNOTATION_CAP];
const R_NOTE_LIST: Shape = &[&[
    req("count", Ty::Int),
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
    req_of("notes", Ty::Array, R_NOTE_READ),
]];
const R_NOTE_REMOVE: Shape = &[&[
    req("id", Ty::Str),
    req("short_id", Ty::Int),
    req("removed", Ty::Bool),
]];
const R_NOTE_PROMOTE: Shape = &[&[
    req_of("note", Ty::Object, R_NOTE),
    opt_of(
        "task",
        Ty::Object,
        &[&[
            req("id", Ty::Str),
            req("short_id", Ty::Int),
            req("title", Ty::Str),
            req("status", Ty::Str),
            nul("project", Ty::Str),
        ]],
    ),
    opt_of(
        "doc",
        Ty::Object,
        &[&[
            req("id", Ty::Str),
            req("title", Ty::Str),
            nul("project", Ty::Str),
            req("standing", Ty::Bool),
            req("created", Ty::Str),
        ]],
    ),
]];

pub(super) const CASES: &[Case] = &[
    case(
        "note.add",
        "a note with a link, filed under a project",
        |e| {
            e.project_create(&json!({ "name": "home" }))
                .expect("project");
            json!({ "body": "read https://example.com", "project": "home" })
        },
        R_NOTE,
    ),
    case(
        "note.list",
        "every status, searched and filtered to links",
        |e| {
            e.note_add(&json!({ "body": "see https://example.com" }))
                .expect("note");
            // A cap shorter than the body, so D148's pair is observed.
            json!({ "status": "all", "links": true, "query": "example", "limit": 10, "offset": 0, "max_body_bytes": 3 })
        },
        R_NOTE_LIST,
    ),
    case(
        "note.get",
        "one note by short id",
        |e| {
            e.note_add(&json!({ "body": "find me" })).expect("note");
            json!({ "id": 1, "max_body_bytes": 3 })
        },
        R_NOTE_READ,
    ),
    case(
        "note.update",
        "a note archived and corrected at its rev",
        |e| {
            e.note_add(&json!({ "body": "draft" })).expect("note");
            json!({ "id": 1, "body": "better", "status": "archived", "expected_rev": 0 })
        },
        R_NOTE,
    ),
    case(
        "note.remove",
        "a note, by short id",
        |e| {
            e.note_add(&json!({ "body": "gone soon" })).expect("note");
            json!({ "id": 1, "expected_rev": 0 })
        },
        R_NOTE_REMOVE,
    ),
    case(
        "note.promote",
        "a note filed as a task",
        |e| {
            e.note_add(&json!({ "body": "ship it\nwith detail" }))
                .expect("note");
            json!({ "id": 1, "to": "task", "expected_rev": 0 })
        },
        R_NOTE_PROMOTE,
    ),
    case(
        "note.promote",
        "a note filed as a memory doc under a given title",
        |e| {
            e.note_add(&json!({ "body": "a lesson" })).expect("note");
            json!({ "id": 1, "to": "memory", "title": "Lesson" })
        },
        R_NOTE_PROMOTE,
    ),
];
