//! `note.*`: the frozen answers.

use crate::task_rows::ANNOTATION_CAP;
use crate::vocabulary::{nul, opt_of, req, req_of, Field, Shape, Ty};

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
pub(super) const R_NOTE: Shape = &[NOTE_EXPORT_ROW, NOTE_HAS_LINKS];

/// D241 addendum: the two reads that take `max_body_bytes` carry D148's pair.
pub(super) const R_NOTE_READ: Shape = &[NOTE_EXPORT_ROW, NOTE_HAS_LINKS, ANNOTATION_CAP];
pub(super) const R_NOTE_LIST: Shape = &[&[
    req("count", Ty::Int),
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
    req_of("notes", Ty::Array, R_NOTE_READ),
]];
pub(super) const R_NOTE_REMOVE: Shape = &[&[
    req("id", Ty::Str),
    req("short_id", Ty::Int),
    req("removed", Ty::Bool),
]];
pub(super) const R_NOTE_PROMOTE: Shape = &[&[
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
