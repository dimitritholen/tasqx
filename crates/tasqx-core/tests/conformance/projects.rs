//! `project.*`: the frozen answers.

use crate::vocabulary::{nul, req, req_of, Field, Shape, Ty};

const PROJECT_LIST_ROW: &[Field] = &[
    req("id", Ty::Str),
    req("name", Ty::Str),
    nul("description", Ty::Str),
    req("archived", Ty::Bool),
    req("default", Ty::Bool),
];

pub(super) const R_PROJECT_CREATE: Shape = &[&[
    req("id", Ty::Str),
    req("name", Ty::Str),
    req("default", Ty::Bool),
    // Always present, null only in a store with no default at all. §4 makes
    // this the key by which a caller who did NOT claim the default still learns
    // where a bare `task.add` will go.
    nul("current_default", Ty::Str),
]];
pub(super) const R_PROJECT_LIST: Shape = &[&[
    req("count", Ty::Int),
    // D325, additive: the page every other list has.
    req("total", Ty::Int),
    nul("next_offset", Ty::Int),
    // Whether the STORE has ever held a task, regardless of this call's
    // `include_archived` — the fact that tells a fresh store apart from one
    // whose projects are simply all archived (#233).
    req("store_empty", Ty::Bool),
    req_of("projects", Ty::Array, &[PROJECT_LIST_ROW]),
]];
pub(super) const R_PROJECT_USE: Shape = &[&[
    req("name", Ty::Str),
    req("default", Ty::Bool),
    nul("previous", Ty::Str),
]];
pub(super) const R_PROJECT_ARCHIVE: Shape = &[&[
    req("name", Ty::Str),
    req("archived", Ty::Bool),
    req("default_cleared", Ty::Bool),
    // D89: the open work this archive leaves behind, counted in the same
    // transaction as the archive itself — never omitted, so a caller cannot
    // mistake "this build does not report it" for "nothing was left".
    req("open_tasks", Ty::Int),
    req("open_overdue", Ty::Int),
]];
pub(super) const R_PROJECT_UNARCHIVE: Shape = &[&[
    req("name", Ty::Str),
    req("archived", Ty::Bool),
    req("open_tasks", Ty::Int),
]];
